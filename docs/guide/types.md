---
title: Types
summary: Annotations, aliases, constraints, optionals and generics.
order: 5
---

A `type` declaration names a shape. It is an alias, so two records with the
same fields are the same type whatever they are called.

```monty
type Point = {x: num, y: num}

fn length(p: Point) -> num {
  return abs(p.x) + abs(p.y)
}

print(length({x: 3, y: -4}))
```

```text
7
```

## Constraints

`where` narrows a type with a boolean expression. `it` names the value.

```monty
type Port = num where it >= 1 and it <= 65535
type Name = str where len(it) >= 1

fn open(host: Name, port: Port) -> str {
  return "${host}:${port}"
}

print(open("example.org", 443))
```

```text
example.org:443
```

A constraint may read other fields of the same record.

```monty
type Span = {start: dur, end: dur where it > start}

let c = {start: 10s, end: 45s} as Span
print(c.end)
```

```text
45s
```

## Literal choices

`or` between literals makes a type with a fixed set of values, and `match`
can exhaust it.

```monty
type Currency = "USD" or "AUD" or "EUR"

fn symbol(c: Currency) -> str {
  return match c {
    "USD" => "$"
    "AUD" => "A$"
    "EUR" => "€"
  }
}

print(symbol("EUR"))
```

```text
€
```

## Optionals

`T?` is a value that may be absent. `??` supplies a default.

```monty
type Receipt = {total: num, tax: num?}

fn charged(r: Receipt) -> num {
  return r.total + (r.tax ?? 0)
}

print(charged({total: 100, tax: 8}))
print(charged({total: 100, tax: missing}))
```

```text
108
100
```

## Composing types

`&` intersects two record types, and `...` copies a record.

```monty
type Receipt = {vendor: str, total: num}
type Stamped = Receipt & {seen: dur}

let r = {vendor: "ACME", total: 12}
let s = {...r, seen: 3s} as Stamped

print(s.vendor, s.seen)
```

```text
ACME 3s
```

## Generics

```monty
type Pair[T] = {left: T, right: T}

fn swap[T](p: Pair[T]) -> Pair[T] {
  return {left: p.right, right: p.left}
}

print(swap({left: 1, right: 2}))
print(swap({left: "a", right: "b"}))
```

```text
{left: 2, right: 1}
{left: "b", right: "a"}
```

## Reading untyped data

`Json` has no fields and no methods. `as` is the one door into typed code.

```monty
type Order = {sku: str, qty: num where it >= 1}

let raw = json_text("""{"sku": "A-11", "qty": 3}""")
let order = raw as Order
print(order.qty)
```

```text
3
```

`as?` gives `missing` instead of stopping, and binding a second name gives the
list of issues.

```monty
type Order = {sku: str, qty: num where it >= 1}

let bad = json_text("""{"sku": "A-11", "qty": 0}""")
print(bad as? Order)

let order, issues = bad as Order
print(len(issues), issues[0].message)
```

```text
missing
1 0 fails qty >= 1
```

Over a list type, the same binding partitions the rows that fit from the ones
that do not.

```monty
type Order = {sku: str, qty: num where it >= 1}

let rows = json_text("""[{"sku": "A", "qty": 2}, {"sku": "B", "qty": 0}]""")
let good, bad = rows as Order[]

print(len(good), len(bad))
print(bad[0].path)
```

```text
1 1
[1].qty
```

When you do not know the shape, ask it. `kind` names what a value is, `names` and
`at` walk an object, `items` walks an array, and `text` turns it back into JSON.

```monty
let raw = json_text("""{"site": "north", "ph": [6.5, 7]}""")
print(raw.kind(), raw.names())
print(raw.at("site") as? str, raw.at("ph")?.kind())
```

```text
object ["site", "ph"]
north array
```
