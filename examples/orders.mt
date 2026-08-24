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

owed(items[0])
