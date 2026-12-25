# A report from a messy CSV export. Rows that do not fit the type are named
# and left out, and the rest are summed by region.
# Run: monty run demos/apps/sales.mt demos/apps/data/orders.csv --top 3

use "csv"

type Order = {
  id: str where len(it) >= 1,
  region: str in ["north", "south", "east", "west"],
  product: str,
  units: num where it >= 1 and it == floor(it),
  price: num where it >= 0,
}

## Sum up an export of orders.
##
## path: the CSV file
## top: how many products to rank
@derive(Args(name: "sales"))
type Options = {
  path: str,
  top: num where it >= 1 = 5,
}

type Sum = {
  name: str,
  value: num,
}

fn worth(o: Order) -> num => o.units * o.price

fn sums(orders: Order[], key: fn(Order) -> str) -> Sum[] {
  let by: Map[str, num] = Map()
  for o in orders {
    by[key(o)] = (by.get(key(o)) ?? 0) + worth(o)
  }
  return by.keys().map(fn(k: str) => {name: k, value: by[k]}).sort(by: fn(s: Sum) => s.value, desc: true)
}

fn bars(rows: Sum[], width: num = 32) -> str {
  let most = rows.map(fn(s: Sum) => s.value).max() ?? 0
  let name = rows.map(fn(s: Sum) => len(s.name)).max() ?? 0
  let line = fn(s: Sum) -> str { let bar = "█".repeat(if most > 0 { round(s.value / most * width) } else { 0 }) return "  ${s.name.pad_end(name)}  ${"${round(s.value)}".pad_start(7)}  ${bar}" }
  return rows.map(line).join("\n")
}

fn report(path: str, top: num) -> str {
  let orders, bad = csv.typed(path, {units: "num", price: "num"}) as Order[]
  let parts = [
    "${len(orders)} orders worth ${round(orders.sum_by(worth))}",
    bars(sums(orders, fn(o: Order) => o.region)),
    "Best sellers",
    bars(sums(orders, fn(o: Order) => o.product).take(top)),
  ]
  if bad != [] {
    parts.push("Left out")
    parts.push(bad.map(fn(b: {message: str, path: str}) => "  ${b.path}  ${b.message}").join("\n"))
  }
  return parts.join("\n\n")
}

fn main() {
  let {path, top} = Options.parse()
  print(report(path, top))
}

test "good rows are summed and bad ones are named" {
  let export = "id,region,product,units,price\na,north,tea,2,10\nb,south,cup,1,5\nc,north,cup,x,5\nd,mars,tea,1,1\n"
  provide MemFs(Map()) {
    Fs.write("orders.csv", export)
    let text = report("orders.csv", 5)
    assert "2 orders worth 25" in text
    assert "[2].units" in text
    assert "[3].region" in text
  }
}

test "the longest bar fills the width" {
  let drawn = bars([{name: "a", value: 10}, {name: "bb", value: 5}], width: 4)
  assert drawn == "  a        10  ████\n  bb        5  ██"
}

test "an empty export is a short report" {
  provide MemFs(Map()) {
    Fs.write("orders.csv", "id,region,product,units,price\n")
    assert report("orders.csv", 5).starts_with("0 orders worth 0")
  }
}

layer Typed(line: str[]): Proc {
  fn args() -> str[] => line
  fn env(name: str) -> str? => missing
  fn sh(command: str) -> {code: num, out: str, err: str} => {code: 1, out: "", err: ""}
}

test "a line names the file and how many to rank" {
  provide Typed(["orders.csv", "--top", "2"]) {
    assert Options.parse() == {path: "orders.csv", top: 2}
  }
  provide Typed(["orders.csv", "--top", "0"]) {
    assert fails {
      Options.parse()
    }
  }
}
