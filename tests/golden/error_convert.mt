# Converting without binding the issues raises on the first bad row.

type Order = {
  id: str,
  total: num where it >= 0,
}
let rows = json_text("[{\"id\": \"a\", \"total\": 1}, {\"id\": \"b\", \"total\": -1}]")
print("before")
let orders = rows as Order[]
print(orders)
