---
title: Collections
summary: What a list can do, and tuples, maps and sets.
order: 2.5
---

## Lists

`sort` takes a function that picks what to sort by, and `desc` turns it round.
`unique` and `chunk` take one too. `chunk` starts a new run wherever the key
changes, so sort first to group a whole list.

```monty
type Mark = {id: num, grade: str}

let marks: Mark[] = [{id: 1, grade: "a"}, {id: 2, grade: "a"}, {id: 3, grade: "b"}]
print(marks.sort(by: fn(m) => m.id, desc: true).map(fn(m) => m.id))
print(marks.unique(by: fn(m) => m.grade).map(fn(m) => m.id))
print(marks.chunk(by: fn(m) => m.grade).map(fn(run) => len(run)))
```

```text
[3, 2, 1]
[1, 3]
[2, 1]
```

`pairs` and `windows` slide along a list. `stride` takes every nth element.

```monty
let temps = [3, 5, 4, 9]
print(temps.pairs().map(fn(w) => w[1] - w[0]))
print(temps.windows(3))
print(range(0, 10).stride(3))
```

```text
[2, -1, 5]
[[3, 5, 4], [5, 4, 9]]
[0, 3, 6, 9]
```

`range(n)` counts to `n`, `range(a, b)` counts from `a`, and a third argument is
the step. `range(5, 0)` is empty, so counting down needs its step written out.

```monty
print(range(4), range(0, 10, 2), range(10, 0, -2), range(5, 0))
```

```text
[0, 1, 2, 3] [0, 2, 4, 6, 8] [10, 8, 6, 4, 2] []
```

An empty list has no first element and no largest one, so `first`, `last`,
`find`, `min`, `max`, `min_by` and `max_by` can all give `missing`. `compact`
drops the gaps from a list and leaves plain values.

```monty
let empty: num[] = []
print(empty.first(), empty.max() ?? 0)
print(["a1", "b", "c2"].map(fn(s) => s.search("[0-9]")).compact())
```

```text
missing 0
["1", "2"]
```

`push` adds to the end of the list itself. The other methods on this page give a
new one. [Builtins](/docs/builtins) lists every method.

## Tuples

A tuple has a fixed number of positions, each with its own type.

```monty
let p = (3, "north")
let (count, site) = p
print(p, p[0], site)
```

```text
(3, "north") 3 north
```

Write a position out, as in `p[0]`. A computed one has no type to give. Tuples
compare position by position, which makes them good keys.

## Maps

`m[k]` stops the program when there is no such key. `get` gives `missing`.

```monty
let counts = Map()
for w in "the cat and the hat".words() {
  counts[w] = (counts.get(w) ?? 0) + 1
}
print(counts)
print(counts.keys().max_by(fn(k: str) => counts[k]), counts.has("dog"))
```

```text
Map{"the": 2, "cat": 1, "and": 1, "hat": 1}
the false
```

A map keeps the order its keys went in. Give its type when nothing after it
shows what it holds.

```monty
let grid: Map[(num, num), str] = Map()
grid[(3, -1)] = "base"
for (row, col) in [(1, 2), (3, -1)] {
  print(row, col, grid.get((row, col)) ?? "empty")
}
```

```text
1 2 empty
3 -1 base
```

## Sets

`add` says whether the element was new.

```monty
let seen = Set()
print([3, 1, 3, 2, 1].filter(fn(n: num) => seen.add(n)))
print(seen, 2 in seen)
```

```text
[3, 1, 2]
Set{3, 1, 2} true
```

A key or an element needs an order, so a record cannot be one.

```monty-error
let seen = Set([{site: "a"}])
```

```text
error (line 1, col 15): a set element must have an order, and {site: str} has none
```
