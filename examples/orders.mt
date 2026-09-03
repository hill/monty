# Marshal a JSON export into typed records. No models, no network.
# Run: just run examples/orders.mt

type Currency = "USD" or "AUD" or "EUR"

type Item = {
  qty: num where it >= 1,
  sku: str,
  unit: num where it >= 0,
}

type Order = {
  currency: Currency = "USD",
  customer: str where len(it) >= 1,
  discount: num?,
  id: str,
  items: Item[],
  total: num where it >= 0,
}

fn line_total(i: Item) -> num {
  return i.qty * i.unit
}

## How much is owed for an order, including discount if present.
fn owed(o: Order) -> num {
  let t = 0
  for i in o.items {
    t = t + line_total(i)
  }
  return t - (o.discount ?? 0)
}

# Binding the issues is what stops a bad row from ending the program:
# orders holds the rows that fit, err the issues of the rows that do not,
# with [row] paths. Drop the second name and a bad row raises.
let orders, err = json("examples/orders.json") as Order[]

for o in orders {
  print("${o.id}: ${o.customer} owes ${owed(o)} ${o.currency}")
}
for issue in err {
  print("rejected:", issue)
}

# When the rejects do not matter, @ keeps what fits, like evidence @ 0.9.
print(len(json("examples/orders.json") @ Order[]), "clean rows")

let items = json("examples/orders.json") @ Order[]
# print(items)

# Tests live beside the code they check. `monty run` skips them, `monty lint`
# still checks them, and `monty test` runs them.

test "a line total multiplies quantity by unit price" {
  assert line_total({qty: 3, sku: "MT-100", unit: 4}) == 12
}

# A literal cannot satisfy Order directly: `currency: "AUD"` types as str,
# and str does not flow into the Currency union. Going through `as` is the
# way, and it checks every constraint on the way in.
fn one_line_order(discount: num?) -> Order {
  return {currency: "AUD", customer: "Nadia", discount: discount, id: "A-1", items: [{qty: 2, sku: "MT-100", unit: 10}], total: 20} as Order
}

test "owed subtracts a discount" for {discount, want} in [
  {discount: 5, want: 15},
  {discount: 0, want: 20},
  {discount: 20, want: 0},
] {
  assert owed(one_line_order(discount)) == want
}

test "owed leaves an order with no discount alone" {
  assert owed(one_line_order(missing)) == 20
}

test "the malformed row is rejected, not silently dropped" {
  assert len(orders) == 2
  assert len(err) == 4
  assert err[0].path == "[2].currency"
}

test "a row that breaks a constraint does not convert" {
  assert fails {
    json_text("[{\"customer\": \"\", \"id\": \"x\", \"items\": [], \"total\": 1}]") as Order[]
  }
}

# `discount` is a `num?`, so a list of discounts carries the absences with
# it until something drops them. That is what `compact` is for.

test "the discounts actually given, without the gaps" {
  let some = [one_line_order(5), one_line_order(missing), one_line_order(20)]
  let given = some.map(fn(o: Order) => o.discount).compact()
  assert given == [5, 20]
  assert given.sum() == 25
}

test "one order per currency, the first of each" {
  assert orders.unique(by: fn(o: Order) => o.currency).map(fn(o: Order) => o.id) == ["A-1041", "A-1042"]
}

# `chunk(by:)` starts a run wherever the key changes, so it groups
# neighbours. Sort first to group across the whole list.
test "chunking skus, before and after a sort" {
  let skus = orders.flat_map(fn(o: Order) => o.items).map(fn(i: Item) => i.sku)
  assert skus == ["MT-100", "MT-201", "MT-100"]
  assert skus.chunk(by: fn(s: str) => s) == [["MT-100"], ["MT-201"], ["MT-100"]]
  assert skus.sort().chunk(by: fn(s: str) => s) == [["MT-100", "MT-100"], ["MT-201"]]
}

test "the step between each neighbouring pair of totals" {
  let totals = [10, 14, 9]
  assert totals.pairs().map(fn(w: num[]) => w[1] - w[0]) == [4, -5]
  assert totals.windows(2) == totals.pairs()
  assert totals.windows(4) == []
}

test "range steps, and counts down only when the step says so" {
  assert range(0, 10, 3) == [0, 3, 6, 9]
  assert range(10, 0, -3) == [10, 7, 4, 1]
  assert range(5, 0) == []
  assert range(0, 6).stride(2) == [0, 2, 4]
}
