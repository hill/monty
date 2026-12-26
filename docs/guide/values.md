---
title: Values
summary: Numbers, text, lists, records, durations and absence.
order: 2
---

`let` declares a binding. Types are inferred everywhere except on a parameter.

```monty
let n = 3
let name = "monty"
let ready = true
let xs = [1, 2, 3]
let user = {name: "tom", admin: true}
```

## Numbers

One numeric type, `num`. No separate integer.

```monty
print(7 / 2, floor(7 / 2), round(2.5), abs(-3))   # a half rounds to even
print(min(3, 1, 2), max(3, 1, 2), [1, 2, 3].sum())
```

```text
3.5 3 2 3
1 3 6
```

`str(x, places)` writes a fixed number of decimals, for a report or a column of
figures. `cumsum` keeps a running total, and `scan` keeps every step of a
`reduce`.

```monty
print(str(2 / 3, 3), str(5, 2))
print([1, 2, 3].cumsum(), [1, 2, 3, 4].scan(fn(total, x) => total * x, 1))
```

```text
0.667 5.00
[1, 3, 6] [1, 2, 6, 24]
```

`&`, `|`, `^`, `<<`, `>>` and a leading `~` work on the bits of whole numbers. A
fraction is refused. So is `^` beside a written-out number, because a power is `**`.

```monty
let flags = 5
let mask = 3
print(flags & mask, flags | mask, flags ^ mask, 1 << 3, ~flags)
```

```text
1 7 6 8 -6
```

## Text

```monty
let s = "  Q3 Roadmap, draft  "

print(s.trim())
print(s.trim().lower().replace(" ", "-"))
print("a,b,c".split(","))
print("7".pad_start(3, "0"), "ab".repeat(3))
```

```text
Q3 Roadmap, draft
q3-roadmap,-draft
["a", "b", "c"]
007 ababab
```

`${}` puts any expression in a string. Strings insert raw, every other value
uses its canonical presentation, so there is no format language.

```monty
let xs = [1, 2, 3]
print("${len(xs)} items, doubled to ${xs.map(fn(x: num) -> num { return x * 2 })}")
```

```text
3 items, doubled to [2, 4, 6]
```

Three quotes at each end hold text exactly as it was pasted. A quote, a
backslash and a `${` mean nothing in there, which suits JSON, a regular
expression and LaTeX.

```monty
fn reading() -> str {
  return """
    {
      "site": "north",
      "note": "pH \u00b1 0.1"
    }
    """
}

print(reading())
print("plot 7".search("""\d+"""), """a "quoted" word""")
```

```text
{
  "site": "north",
  "note": "pH \u00b1 0.1"
}
7 a "quoted" word
```

The line breaks next to the quotes are not part of the text. The indentation of
the closing quotes comes off every line, as far as the lines share it.

`+` joins two strings and nothing else. A search takes a regular expression, and
`count` and `replace` take plain text.

```monty
print("a1b22".find_all("[0-9]+"), "error: late".matches("^error"))
print("banana".count("an"), "one two".words())
print(ord("a"), chr(98))
```

```text
["1", "22"] true
2 ["one", "two"]
97 b
```

## Lists

```monty
let xs = [4, 1, 3]

print(xs[0], xs[1:], len(xs))
print(xs.map(fn(x: num) -> num { return x * 10 }))
print(xs.filter(fn(x: num) -> bool { return x > 2 }))
print(xs.reduce(fn(a: num, b: num) -> num { return a + b }, 0))
print(["a", "b"].join("-"))
```

```text
4 [1, 3] 3
[40, 10, 30]
[4, 3]
8
a-b
```

[Collections](/docs/collections) has the rest, with tuples, maps and sets.

## Records

A record's fields are part of its type. Two records with the same fields are
the same type.

```monty
let user = {name: "tom", admin: true}
let seen = {...user, seen: 3}

print(user.name, seen.seen)
print(fields(seen))
```

```text
tom 3
["name", "admin", "seen"]
```

Destructuring works in `let`, in parameters and in a `for` loop.

```monty
let {name, admin} = {name: "tom", admin: true}
print(name, admin)
```

```text
tom true
```

A list comes apart too, and `...` takes what is left.

```monty
let [first, ...rest] = [1, 2, 3]
print(first, rest)
```

```text
1 [2, 3]
```

## Durations

A number with a trailing `s` is a duration, and durations add.

```monty
let clip = 90s
print(clip + 30s)
```

```text
2m0s
```

## Absence

`missing` is a value that is not there. It is not a failure, and it flows
through a program until something supplies a default with `??`.

```monty
let tax = missing
print(tax == missing, tax ?? 0)
```

```text
true 0
```

An optional type is written `T?`. Use [fail] when a program cannot go on,
and `missing` when a value is simply absent.
