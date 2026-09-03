# Type aliases carry the rules. `as` is the one door untyped data enters.

type Currency = "USD" or "AUD" or "EUR"

type Order = {
  currency: Currency = "USD",
  customer: str where len(it) >= 1,
  id: str,
  note: str?,
  total: num where it >= 0,
}

let one = json_text("{\"id\": \"a-1\", \"customer\": \"Nadia\", \"total\": 129.5, \"currency\": \"AUD\"}")
let order = one as Order
print(order)
print(order.id, order.customer, order.total, order.currency, order.note ?? "-")

let batch = json_text("[\n  {\"id\": \"a-1\", \"customer\": \"Nadia\", \"total\": 1},\n  {\"id\": \"a-2\", \"customer\": \"\", \"total\": -3},\n  {\"id\": \"a-3\", \"customer\": \"Ada\", \"total\": 2, \"currency\": \"EUR\"},\n  {\"id\": \"a-4\", \"customer\": \"Bo\", \"total\": 3, \"currency\": \"YEN\"}\n]")
let orders, issues = batch as Order[]
for o in orders {
  print("${o.id}: ${o.customer} owes ${o.total} ${o.currency}")
}
for issue in issues {
  print("rejected ${issue.path}: ${issue.message}")
}

type Point = {
  x: num,
  y: num,
}
type Line = {
  from: Point,
  to: Point,
}
let line = json_text("{\"from\": {\"x\": 0, \"y\": 0}, \"to\": {\"x\": 3, \"y\": 4}}") as Line
print(line, line.to.x)

type Tally = {
  counts: num[],
  label: str = "none",
}
print(json_text("{\"counts\": [1, 2, 3]}") as Tally)

print(json_of({a: 1, b: [true, false], c: "s"}))
print(json_of([1, 2]))
print(json_of(missing))

let round_trip = json_of({x: 1, y: 2}) as Point
print(round_trip)

type Score = num where it >= 0 and it <= 100
print(json_text("55") as Score)

type Name = str
print(json_text("\"hello\"") as Name)

type Flag = bool
print(json_text("true") as Flag)

let anything = json_text("{\"deep\": {\"list\": [1, \"two\", null]}}")
print(anything)
