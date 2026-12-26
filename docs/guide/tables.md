---
title: Tables
summary: Records stored a field at a time, and arithmetic on whole columns.
order: 5.5
---

A `Table[T]` holds many records of one type. Use it for measurements, sensor
logs and anything else with more rows than you would write by hand.

```monty
type Sample = {t: num, x: num, ok: bool}

let log = Table([
  {t: 0, x: 1, ok: true},
  {t: 1, x: 4, ok: false},
  {t: 2, x: 9, ok: true},
])
print(len(log), log[1])
print(log.x)
```

```text
3 {t: 1, x: 4, ok: false}
Column[1, 4, 9]
```

A field that is `missing` in one row may be missing in any, so the column below
is a `num?`. A mask that rules the gaps out gives plain numbers.

```monty
let soil = Table([{site: "a", ph: 6}, {site: "b", ph: missing}, {site: "c", ph: 7}])
print(soil.ph)
print(soil[soil.ph != missing].ph.mean())
```

```text
Column[6, missing, 7]
6.5
```

A record of columns builds the same table, and so does pushing rows onto an
empty one.

```monty
let a = Table({t: [0, 1], x: [5, 6]})
let b: Table[{t: num, x: num}] = Table()
b.push({t: 0, x: 5})
b.push({t: 1, x: 6})
print(a == b)
```

```text
true
```

## Columns

An operator works a value at a time, and a lone number pairs with every
value. Lists keep their own `+`, which joins them. `Column(xs)` and
`c.list()` cross between the two.

```monty
let log = Table({t: [0, 1, 2], x: [1, 4, 9]})
print(log.x * 2 + 1)
print((log.x - log.x.mean()) / log.x.sd())
print((log.x[1:] - log.x[:-1]).list())
```

```text
Column[3, 9, 19]
Column[-0.907265, -0.164957, 1.07222]
[3, 5]
```

`with` gives back a new table with columns added or replaced.

```monty
let log = Table({t: [1, 2], x: [4, 10]})
print(log.with(speed: log.x / log.t))
```

```text
Table{t: [1, 2], x: [4, 10], speed: [4, 5]}
```

One plain value fills the whole column, as in `log.with(site: "north")`.

## Joining two tables

`join` pairs the rows that share a key. `left_join` keeps every row of the
first table, and what the second one lacks is `missing`.

```monty
let soil = Table({site: ["a", "b", "c"], ph: [6, 7, 8]})
let rain = Table({site: ["b", "a"], mm: [40, 90]})
print(soil.join(rain, on: "site"))
print(soil.left_join(rain, on: "site").mm)
```

```text
Table{site: ["a", "b"], ph: [6, 7], mm: [90, 40]}
Column[90, 40, missing]
```

A key that occurs twice in the second table gives two rows. Two columns with
one name are refused, so no measurement replaces another unseen.

## Choosing rows

A comparison gives a column of bools, and that column picks rows.

```monty
let log = Table({t: [0, 1, 2], x: [1, 4, 9]})
print(log[log.x > 2 and log.t < 2])
print((log.x > 2).count(), (log.x > 0).all())
```

```text
Table{t: [1], x: [4]}
2 true
```

A condition wants one answer, so a column of them is refused.

```monty-error
let c = Column([1, 2])
if c > 1 {
  print("big")
}
```

```text
error (line 2, col 6): a column of bools is many answers, and a condition wants one
  try: (t.x > 0).all() or (t.x > 0).any()
```

## Writing

`t[i].x = v`, `t.x[i] = v`, `t[i] = row` and `t.x = column` all change the
table. A row or a column bound to a name is a copy, and the checker refuses
the write a loop would lose.

```monty-error
let log = Table({t: [0, 1], x: [1, 4]})
for r in log {
  r.x = 0
}
```

```text
error (line 3, col 5): r is a copy of a table row, so this write would be lost
  try: t[i].x = ..., or a whole column at once, t.x = t.x * 2
```

## Reading JSON

`as` checks every row. It takes an array of rows or an object of columns.

```monty
let raw = json_text("""{"t": [0, 1], "x": [1.5, 2.5]}""")
let log = raw as Table[{t: num, x: num where it > 0}]
print(log.x.sum())
```

```text
4
```
