# A type can make up its own test data. Each test below runs on a hundred
# baskets, and a failure is shrunk to the smallest basket that shows it.
# Run: monty test demos/language/properties.mt

@derive(Gen)
type Item = {
  name: str where len(it) >= 1,
  pence: num where it >= 0 and it <= 10000,
  count: num where it >= 1 and it <= 9,
}

@derive(Gen)
type Basket = {
  items: Item[],
  voucher: (num where it >= 0 and it <= 500)?,
}

fn subtotal(b: Basket) -> num => b.items.sum_by(fn(i) => i.pence * i.count)

fn off(b: Basket) -> num => if b.voucher == missing { 0 } else { b.voucher }

## What the customer pays. A voucher never turns into cash.
fn total(b: Basket) -> num => max(subtotal(b) - off(b), 0)

test "nobody is paid to shop" for b in Basket.gen() {
  assert total(b) >= 0
  assert total(b) <= subtotal(b)
}

test "the order of the items makes no difference" for b in Basket.gen() {
  assert total({...b, items: b.items.reverse()}) near total(b)
}

test "a basket survives a trip through JSON" for b in Basket.gen() {
  assert json_of(b) as Basket == b
}
