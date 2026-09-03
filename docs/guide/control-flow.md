---
title: Control flow
summary: Conditions, loops, matching and early exits.
order: 4
---

A condition must be a real `bool`. There is no truthiness.

```monty
let xs = [4, 1, 3]

for x in xs {
  if x > 2 {
    print("big:", x)
  } else {
    print("small:", x)
  }
}
```

```text
big: 4
small: 1
big: 3
```

## while and break

```monty
let n = 1
while n < 100 {
  n = n * 3
  if n > 50 {
    break
  }
}
print(n)
```

```text
81
```

## Matching

`match` takes patterns, and the checker requires the arms to cover the type.

```monty
fn triage(order: {vendor: str, total: num, tax: num?}) -> str {
  return match order {
    {tax: missing, total: t} if t > 300 => "review"
    {vendor: "ACME"} => "known supplier"
    _ => "auto"
  }
}

print(triage({vendor: "Other", total: 340, tax: missing}))
print(triage({vendor: "ACME", total: 20, tax: 2}))
print(triage({vendor: "Other", total: 20, tax: 2}))
```

```text
review
known supplier
auto
```

Patterns bind, so an arm can name the parts it matched.

```monty
let point = {x: 3, y: 0}

print(match point {
  {x: 0, y: 0} => "origin"
  {x: a, y: 0} => "on the x axis at ${a}"
  {x: 0, y: b} => "on the y axis at ${b}"
  {x: a, y: b} => "at ${a},${b}"
})
```

```text
on the x axis at 3
```

## Missing an arm is an error

Leave a case out and the program does not run.

```monty-error
let flag = true

print(match flag {
  true => "yes"
})
```

```text
error (line 3, col 7): match does not cover false
  try: add an arm, or end with _ => ...
```

## Iterating a record

```monty
let totals = {jan: 10, feb: 14, mar: 9}

for name in fields(totals) {
  print(name)
}
```

```text
jan
feb
mar
```
