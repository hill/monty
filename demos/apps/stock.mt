# One checkout, run against a shelf in memory, the same shelf behind a server,
# and a wrapper that remembers what was asked. The checkout never changes.
# Run: monty run demos/apps/stock.mt

use "http"

type Count = num where it >= 1

type Item = {
  sku: str,
  price: num where it >= 0,
  left: num,
}

type Line = {
  sku: str,
  count: Count = 1,
}

@derive(Http)
service Stock {
  @get("/items/{sku}")
  fn look(sku: str) -> Item?

  @post("/items/{sku}/reserve")
  fn reserve(sku: str, count: Count) -> bool
}

layer Shelf(items: Item[]): Stock {
  let held = items.map(fn(i: Item) => {...i})

  fn look(sku: str) -> Item? => held.find(fn(i: Item) => i.sku == sku)

  fn reserve(sku: str, count: Count) -> bool {
    for item in held {
      if item.sku == sku and item.left >= count {
        item.left = item.left - count
        return true
      }
    }
    return false
  }
}

layer Noted(asked: str[]): Stock {
  fn look(sku: str) -> Item? {
    asked.push("look ${sku}")
    return Stock.look(sku)
  }

  fn reserve(sku: str, count: Count) -> bool {
    asked.push("reserve ${count} ${sku}")
    return Stock.reserve(sku, count)
  }
}

type Receipt = {
  total: num,
  short: str[],
}

fn checkout(basket: Line[]) -> Receipt {
  let receipt = {total: 0, short: [] as str[]}
  for line in basket {
    let item = Stock.look(line.sku)
    if item != missing and Stock.reserve(line.sku, line.count) {
      receipt.total = receipt.total + item.price * line.count
    } else {
      receipt.short.push(line.sku)
    }
  }
  return receipt
}

let shelf = [{sku: "tea", price: 12, left: 3}, {sku: "cup", price: 20, left: 1}] as Item[]
let basket = [{sku: "tea", count: 2}, {sku: "cup", count: 2}, {sku: "jam", count: 1}] as Line[]

fn main() {
  provide Shelf(shelf) {
    let server = http.start(0, Stock.handle)
    provide Stock.client(server.url()) {
      print(server.url(), checkout(basket))
    }
    server.stop()
  }
}

test "a shelf in memory" {
  provide Shelf(shelf) {
    assert checkout(basket) == {total: 24, short: ["cup", "jam"]}
    assert (Stock.look("tea") as Item).left == 1
  }
}

test "the same shelf across the network" {
  provide Shelf(shelf) {
    let server = http.start(0, Stock.handle)
    provide Stock.client(server.url()) {
      assert checkout(basket) == {total: 24, short: ["cup", "jam"]}
    }
    server.stop()
    assert (Stock.look("tea") as Item).left == 1
  }
}

test "a wrapper sees every question" {
  let asked: str[] = []
  provide Shelf(shelf) {
    provide Noted(asked) {
      checkout(basket)
    }
  }
  assert asked == ["look tea", "reserve 2 tea", "look cup", "reserve 2 cup", "look jam"]
}
