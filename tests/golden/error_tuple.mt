# A tuple's positions are part of its type, so the checker knows them all.

let p = (3, -1)
print(p[2])
print(p[0.5])
let n = 1
print(p[n])

let (a, b, c) = p
let (d, e) = 5

print(p == (1, 2, 3))
print(p < ("a", "b"))
print(({a: 1}, {a: 2}) < ({a: 1}, {a: 3}))

let bad: Set[({a: num}, num)] = Set()

print(match p {
  (0, 0, 0) => "origin"
  _         => "elsewhere"
})
