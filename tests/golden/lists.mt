# Every list method, each against a populated list and an empty one.

let xs = [3, 1, 2]
let empty: num[] = []

print(xs.map(fn(n: num) => n * 2), empty.map(fn(n: num) => n * 2))
print(xs.filter(fn(n: num) => n > 1), empty.filter(fn(n: num) => n > 1))
print(xs.reduce(fn(a: num, b: num) => a + b, 0), empty.reduce(fn(a: num, b: num) => a + b, 0))
print(["a", "b"].join("-"), [].join("-"))

print(xs.sort(), empty.sort())
print(["pear", "fig", "apple"].sort())
print([30s, 5s, 90s].sort())
print(xs.reverse(), empty.reverse())

print(xs.first(), xs.last())
print(empty.first(), empty.last())

print(xs.contains(2), xs.contains(9))
print(xs.index_of(1), xs.index_of(9))

print(xs.find(fn(n: num) => n > 1), xs.find(fn(n: num) => n > 9))
print(xs.any(fn(n: num) => n > 2), xs.any(fn(n: num) => n > 9))
print(xs.all(fn(n: num) => n > 0), xs.all(fn(n: num) => n > 1))
print(xs.count(fn(n: num) => n > 1), empty.count(fn(n: num) => n > 1))
print(empty.any(fn(n: num) => true), empty.all(fn(n: num) => false))

print([1, 2, 1, 3, 2].unique(), empty.unique())
print([["a"], [], ["b", "c"]].flatten())
print([1, 2].flat_map(fn(n: num) => [n, n * 10]))

print([1, 2, 3, 4, 5].chunk(2), [1].chunk(3), empty.chunk(2))
print(xs.take(2), xs.take(9), xs.drop(2), xs.drop(9))

print(xs.sum(), empty.sum())
print(xs.min(), xs.max(), empty.min(), empty.max())
print([90s, 5s].min(), ["b", "a"].max())

# Sorting a record needs a key, and the key decides the whole order.
type Order = {
  id: str,
  total: num,
}
let orders: Order[] = [{id: "c", total: 30}, {id: "a", total: 10}, {id: "b", total: 30}]
print(orders.sort(by: fn(o: Order) => o.total))
print(orders.sort(by: fn(o: Order) => o.id).reverse())
print(orders.sort(by: fn(o: Order) => o.total).map(fn(o: Order) => o.id))

# desc reverses the comparison, not the list, so c and b keep their order.
print(orders.sort(by: fn(o: Order) => o.total, desc: true).map(fn(o: Order) => o.id))
print(xs.sort(desc: true), ["pear", "fig"].sort(desc: true), empty.sort(desc: true))

print(orders.sum_by(fn(o: Order) => o.total), empty.sum_by(fn(n: num) => n))

# The methods chain, which is the reason they are methods.
print(orders.filter(fn(o: Order) => o.total > 10).sort(by: fn(o: Order) => o.id).map(fn(o: Order) => o.id).join(", "))

# Neighbours. A window shorter than the list gives nothing, and pairs is
# windows of 2 with the size left out.
print(xs.windows(2), xs.windows(9), empty.windows(2))
print(xs.pairs(), [1].pairs(), empty.pairs())
print([3, 5, 4, 9].pairs().map(fn(w: num[]) => w[1] - w[0]))

# Every nth, counting from the first, so a stride of 1 changes nothing.
print(xs.stride(2), xs.stride(1), xs.stride(9), empty.stride(2))

# A key picks out the part of a value that identifies it.
print(orders.unique(by: fn(o: Order) => o.total).map(fn(o: Order) => o.id))
print(orders.unique(by: fn(o: Order) => o.id).map(fn(o: Order) => o.id))
print([1, 2, 1, 3].unique())

# chunk groups neighbours, so a list has to be sorted to group globally.
print([1, 1, 2, 2, 3, 1].chunk(by: fn(n: num) => n))
print([1, 1, 2, 2, 3, 1].sort().chunk(by: fn(n: num) => n))
print(empty.chunk(by: fn(n: num) => n))
print(orders.sort(by: fn(o: Order) => o.total).chunk(by: fn(o: Order) => o.total).map(fn(g: Order[]) => g.map(fn(o: Order) => o.id)))

# compact drops the missing values and the optional from the type with them.
let hits = ["a1", "b", "c2"].map(fn(s: str) -> str? => s.search("[0-9]"))
print(hits, hits.compact())
print([1, 2, 3].map(fn(n: num) -> num? => n).compact())
print(xs.map(fn(n: num) -> num? => missing).compact())

# range counts, and the third argument steps. Down needs a negative one.
print(range(4), range(2, 6), range(0, 10, 2), range(10, 0, -2))
print(range(0), range(5, 0), range(0, 10, 20))

# min_by and max_by take the element, where sort(by:) takes the whole list.
type Person = {
  age: num,
  name: str,
}
let staff: Person[] = [{name: "ada", age: 36}, {name: "bob", age: 24}, {name: "cy", age: 41}]

fn who(p: Person?) -> str {
  return if p == missing { "nobody" } else { p.name }
}
print(who(staff.max_by(fn(p: Person) => p.age)))
print(who(staff.min_by(fn(p: Person) => p.age)))
print(who(staff.min_by(fn(p: Person) => p.name)))
print(who([].max_by(fn(p: Person) => p.age)))
print([1, 2, 3].max_by(fn(n: num) => 0 - n), [1, 2, 3].min_by(fn(n: num) => 0 - n))
print([].max_by(fn(n: num) => n), [].min_by(fn(n: num) => n))
