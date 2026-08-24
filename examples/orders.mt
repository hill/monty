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
  print(f"{o.id}: {o.customer} owes {owed(o)} {o.currency}")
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

owed(items[0])
