# Load a JSON export into sqlite, then query it back out as typed records.
# Run: just run examples/shop.mt

use "../packages/sqlite"

type Currency = "USD" or "AUD" or "EUR"

type Order = {
  currency: Currency = "USD",
  customer: str where len(it) >= 1,
  id: str,
  total: num where it >= 0,
}

let db = sqlite.memory()

sqlite.migrate(db, [{up: "create table orders (id text primary key, customer text, currency text, total real)", version: 1}] as sqlite.Migration[])

# The export is the same file examples/orders.mt reads. One row has no
# currency at all, so the shape going in treats it as optional.
let rows = json("examples/orders.json") @ {currency: str?, customer: str, id: str, total: num}[]
print(sqlite.insert_all(db, "orders", rows), "rows loaded")

# Out again, through the same door: constraints apply on the way in, and a
# row that breaks one is reported rather than silently kept.
let orders, issues = sqlite.all(db, "select id, customer, currency, total from orders") as Order[]

for o in orders {
  print(f"{o.id}: {o.customer} owes {o.total} {o.currency}")
}
for issue in issues {
  print(f"rejected {issue.path}: {issue.message}")
}

# A parameterised query binds through a record, never through the string.
let aud = sqlite.query(db, "select id from orders where currency = :c", {c: "AUD"})
print(len(aud as {id: str}[]), "orders in AUD")

sqlite.close(db)
