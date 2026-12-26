---
title: Tests and docs
summary: Test blocks, tables of cases and examples that run.
order: 10
---

A test lives beside the code it checks. `monty test` runs every `test` block
under the current directory.

```monty
fn total(qty: num, price: num) -> num {
  return qty * price
}

test "a line total multiplies out" {
  assert total(3, 12.5) == 37.5
}
```

## A table of cases

```monty
fn grade(score: num) -> str {
  if score >= 80 { return "high" }
  if score >= 50 { return "pass" }
  return "fail"
}

test "grades" for {score, want} in [
  {score: 90, want: "high"},
  {score: 50, want: "pass"},
  {score: 10, want: "fail"},
] {
  assert grade(score) == want
}
```

## Expecting a failure

`assert fails` passes when its block fails. A `before` or `after` block runs
around every test, and goes above the first of them.

```monty
fn share(total: num, people: num) -> num {
  if people == 0 { fail("nobody to share with") }
  return total / people
}

before { let bill = 90 }

test "a bill splits" {
  assert share(bill, 3) == 30
}

test "nobody cannot pay" {
  assert fails { share(bill, 0) }
}
```

## Numbers that went through arithmetic

`near` compares to one part in a million, or to whatever `within` says.

```monty
print(0.1 + 0.2 == 0.3, 0.1 + 0.2 near 0.3, 9.8 near 10 within 0.5)
```

```text
false true true
```

Two pieces of text have no such default, so `near` refuses them.

```monty-error
print("cat" near "kitten")
```

```text
error (line 1, col 13): meaning has no default tolerance, state one against the similarity
  try: "cat" ~ "kitten" > 0.8
```

## Testing something uncertain

Distributions are seeded per test, so a probabilistic test is repeatable.
`near ... within` compares with a tolerance.

```monty
let two = choice([1, 2, 3, 4, 5, 6]) + choice([1, 2, 3, 4, 5, 6])

test "two dice average seven, near enough" {
  assert mean(two) near 7 within 0.5
}

test "and never leave their range" {
  assert p(two >= 2) == 1
  assert p(two <= 12) == 1
}
```

## Examples that run

A `##` doc comment attaches to the next declaration. An indented line holding
`#=>` is an example, and `monty test` checks it against the value's canonical
presentation.

```monty
## Keep only the elements a test accepts.
##
##     evens([1, 2, 3, 4])  #=> [2, 4]
fn evens(xs: num[]) -> num[] {
  return xs.filter(fn(x: num) -> bool { return x % 2 == 0 })
}

print(evens([1, 2, 3, 4]))
```

```text
[2, 4]
```

A doc comment that attaches to nothing is a parse error, so a description
cannot drift away from the thing it describes. A `[name]` inside one is
checked against scope, so a renamed function breaks the doc that mentions it.

## Reading the docs back

```text
monty doc analysis.mt
monty doc --json stats
```
