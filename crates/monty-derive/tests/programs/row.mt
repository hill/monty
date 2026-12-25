use "sqlite"

type Status = "new" or "paid"

@derive(Row, Gen)
type Order = {
  id: num?,
  sku: str where len(it) >= 1,
  total: num where it >= 0,
  status: Status = "new",
  gift: bool = false,
  tags: str[],
  note: str?,
  extra: Json,
  took: dur,
}

fn order(sku: str, total: num) -> Order {
  return {id: missing, sku: sku, total: total, status: "new", gift: true, tags: ["a", "b"], note: missing, extra: json_of("5"), took: 90s} as Order
}

test "a row comes back as it went in" {
  let db = sqlite.memory()
  Order.create(db)
  let kept = Order.insert(db, order("ABC", 12.5))
  assert kept.id == 1
  assert kept.gift
  assert kept.tags == ["a", "b"]
  assert kept.took == 90s
  assert kept.extra.kind() == "string"
  assert Order.find(db, 1) != missing
  assert Order.find(db, 2) == missing
}

test "a condition takes its values apart from the text" {
  let db = sqlite.memory()
  Order.create(db)
  assert Order.insert_all(db, [order("A", 1), order("B", 20), order("x' or 1 = 1 --", 30)]) == 3
  assert Order.where(db, "total > :least order by total", {least: 10}).map(fn(o: Order) => o.sku) == ["B", "x' or 1 = 1 --"]
  assert len(Order.where(db, "sku = :sku", {sku: "x' or 1 = 1 --"})) == 1
}

test "a row changes and goes" {
  let db = sqlite.memory()
  Order.create(db)
  let kept = Order.insert(db, order("A", 1))
  assert Order.update(db, {...kept, total: 2, status: "paid"})
  assert Order.all(db).map(fn(o: Order) => o.total) == [2]
  assert Order.delete(db, 1)
  assert not Order.delete(db, 1)
  assert Order.all(db) == []
}

test "whatever is made up survives the table" {
  let db = sqlite.memory()
  Order.create(db)
  for _ in range(50) {
    let made = {...Order.draw(), id: missing}
    let kept = Order.insert(db, made)
    assert json_of({...kept, id: missing}).text() == json_of(made).text()
  }
}

@derive(Row(key: "code"))
type Coupon = {
  code: str where len(it) >= 1,
  off: num = 0,
}

test "any text can be looked for, whatever the key has to be" {
  let db = sqlite.memory()
  Coupon.create(db)
  Coupon.insert(db, {code: "ten", off: 10})
  assert Coupon.find(db, "ten") == {code: "ten", off: 10}
  assert Coupon.find(db, "") == missing
}
