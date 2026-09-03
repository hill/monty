# Tuples: fixed positions, each with its own type. A coordinate is two
# numbers whose meaning is their position, which neither a list nor a
# record says.

let p = (3, -1)
print(p, p[0], p[1])

let annotated: (num, num) = (1, 2)
print(annotated)

let mixed = ("a", 30s, true)
print(mixed, mixed[0], mixed[1], mixed[2])

let nested = ((1, 2), (3, 4))
print(nested, nested[0][1])

# Position by position, so the parts decide equality and order.
print((1, 2) == (1, 2), (1, 2) == (1, 3))
print((1, 2) < (1, 3), (2, 0) > (1, 9), (1, 2) <= (1, 2))
print(("a", 1) < ("a", 2), ("b", 0) > ("a", 9))

# Ordered means keyable, so a tuple is a map key and a set element.
let seen: Set[(num, num)] = Set()
print(seen.add(p), seen.add((3, -1)), seen.add((0, 0)))
print(len(seen), seen.items())

let dist: Map[(num, num), num] = Map()
dist[p] = 7
dist[(0, 0)] = 0
print(dist[(3, -1)], dist.get((9, 9)), (0, 0) in dist)

let (x, y) = p
print(x + y)

let ((a, b), rest) = ((1, 2), 3)
print(a, b, rest)

for (row, col) in [(1, 2), (3, 4)] {
  print("cell", row * col)
}

print([(3, 1), (1, 9), (1, 2)].sort())
print([(3, 1), (1, 9)].sort(desc: true))
print([("b", 1), ("a", 2)].contains(("a", 2)))

fn shift(point: (num, num), by: num) -> (num, num) {
  let (px, py) = point
  return (px + by, py + by)
}
print(shift(p, 10))

print(match p {
  (0, 0) => "origin"
  (0, _) => "on the y axis"
  (_, 0) => "on the x axis"
  (a, b) => "${a}/${b}"
})

print(match ("a", 1) {
  ("a", n) if n > 5 => "big a"
  ("a", n)          => "a${n}"
  (s, _)            => s
})
