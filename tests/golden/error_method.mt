# A method the value does not have, and the ones whose element type
# refuses them.

type Order = {
  id: str,
  total: num,
}
let orders: Order[] = [{id: "a", total: 1}]

print([1, 2].scramble())
print(orders.sort())
print([1, 2].flatten())
print(["a"].sum())
print([1, 2].sort(1))
print([1, 2].first(3))
print(["a"].contains(1))
print([1, 2].compact())
print([1, 2].chunk())
print([1, 2].chunk(2, by: fn(n: num) => n))
print([1, 2].unique(3))
print([1, 2].windows())
print(range(1, 2, 3, 4))

print([1, 2].sort(by: fn(n: num) => {id: n}))
print([1, 2].sort(desc: 1))
print([1, 2].sort(reverse: true))
print(orders.sum_by(fn(o: Order) => o.id))
print([1, 2].sum_by())
print("abc".count_matches())

print([1, 2].max_by())
print(orders.max_by(fn(o: Order) => o))
print(Set().add(orders[0]))
print(Map()[orders[0]])
print([1].sort().first().scramble())

fn best[T](xs: T[]) -> T? {
  return xs.sort().first()
}
