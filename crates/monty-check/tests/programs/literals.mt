type Line = {
  sku: str,
  count: num = 1,
}
type Order = {
  lines: Line[],
  first: Line,
  state: "a" or "b" = "a",
}
type Shop = {
  name: str,
  prices: Map[str, num],
}
fn total(ls: Line[]) -> num => ls.map(fn(l) => l.count).sum()
fn count(l: Line) -> num => l.count
fn made(big: bool) -> Line => if big { {sku: "x", count: 9} } else { {sku: "y"} }
type Voucher = {
  voucher: (num where it >= 0)?,
}

test "a literal takes the defaults of the type it is wanted at" {
  let a: Line = {sku: "a"}
  assert a == {sku: "a", count: 1}
  assert str(a) == "{sku: \"a\", count: 1}"
  assert count({sku: "b"}) == 1
  let xs: Line[] = [{sku: "a"}, {sku: "b", count: 2}]
  assert total(xs) == 3
  assert total(xs + [{sku: "c"}]) == 4
  xs.push({sku: "d"})
  xs[0] = {sku: "e"}
  a = {sku: "f"}
  assert a.count + total(xs) == 5
  assert made(true).count + made(false).count == 10
  let o: Order = {lines: [{sku: "a"}], first: {sku: "b"}}
  assert o.lines[0].count + o.first.count == 2
  assert o.state == "a"
  o.first = {sku: "z"}
  assert o.first.count == 1
}

test "a record literal can be a map" {
  let strength: Map[str, num] = {"+": 1, "-": 1, a: 2}
  assert strength["+"] == 1
  assert len(strength) == 3
  strength["*"] = 4
  assert len(strength) == 4
  let shop: Shop = {name: "s", prices: {tea: 2}}
  assert shop.prices["tea"] == 2
  let nested: Map[str, Line[]] = {a: [{sku: "q"}], b: []}
  assert nested["a"][0].count == 1
  let ops: Map[str, fn(num, num) -> num] = {add: fn(a, b) => a + b}
  assert ops["add"](1, 2) == 3
  let none: Map[str, num] = {}
  assert len(none) == 0
}

test "a default may fall outside a constraint" {
  let b: Voucher = {voucher: missing}
  let n = b.voucher ?? -1
  assert n == -1
  let ok: num where it >= 0 = b.voucher ?? 0
  assert ok == 0
  let x: num? = missing
  assert "${x ?? "none"}" == "none"
  x = 3
  assert "is ${x ?? "none"}" == "is 3"
}
