---
title: Distributions
summary: Uncertain numbers, evidence, and the rule about branching.
order: 6
---

A distribution is a value with type `Dist[T]`, carried as a vector of samples.

```monty
let die = choice([1, 2, 3, 4, 5, 6])
let two = die + die

print(mean(two))
print(p(two >= 10))
```

```text
6.809
0.3105
```

## Writing an estimate

`a to b` is a 90% interval. It is the quickest way to say what you believe.

```monty
let cost = 20 to 40

print(mean(cost))
print(p(cost > 35))
```

```text
28.6678
0.1435
```

## Samples pair by index

Reuse is correlated, so a value minus itself is exactly zero. This is the
property a naive implementation gets wrong.

```monty
let d = gauss(100, 15)

print(sd(d))
print(sd(d - d))
print(mean(d - d))
```

```text
15.1901
0
0
```

## Comparison gives evidence

Comparing distributions produces `Dist[bool]`, not `bool`.

```monty
let a = gauss(10, 2)
let b = gauss(11, 2)

print(p(a > b))
print(p((a > b) and (a > 9)))
```

```text
0.3725
0.3495
```

## Branching needs a threshold

```monty-error
let cars = 1 to 4

if cars > 2 {
  print("busy")
}
```

```text
error (line 3, col 9): branching on a distribution (Dist[bool]) without a confidence level
  try: if p(d) > 0.9 { } or if (d) @ 0.9 { }
```

`@` collapses evidence to a bool at a stated confidence.

```monty
let cars = 1 to 4

if (cars > 0) @ 0.99 {
  print("almost certainly some traffic")
}
if (cars > 2) @ 0.9 {
  print("busy")
} else {
  print("not sure enough")
}
```

```text
almost certainly some traffic
not sure enough
```

## Conditioning

`given` keeps the samples where the evidence held. Check `ess` afterwards,
because a narrow condition leaves few samples behind.

```monty
let height = gauss(170, 10)
let tall = given(height, height > 180)

print(round(mean(height)))
print(round(mean(tall)))
print(ess(tall) > 100)
```

```text
170
185
true
```

A bar says the same thing in the notation of probability. `p(a | b)` is the
probability of `a` given `b`.

```monty
let d = gauss(10, 2)
print(round(mean(d | d > 12)), round(p(d > 12 | d > 10), 1))
```

```text
13 0.3
```

A measurement is softer evidence, since it has an error of its own. `observe`
weighs each sample by how well it explains the reading.

```monty
let depth = gauss(10, 2)
let after = depth | observe(depth, 13, sd: 1)
print(round(mean(after)), sd(after) < sd(depth))
```

```text
12 true
```

For evidence that leaves few samples behind, use
[`infer`](/docs/mechanisms), which draws new ones.

## Seeing the shape

`hist`, `boxplot` and `density` return a `View`, which renders in the repl, a
notebook and the website.

```monty
let two = choice([1, 2, 3, 4, 5, 6]) + choice([1, 2, 3, 4, 5, 6])
hist(two)
```

## A worked estimate

```monty
# What will a run of stickers cost, and how sure are we?
let units = 900 to 1100
let unit_cost = 0.18 to 0.34
let setup = 120 to 180

let total = units * unit_cost + setup

print("mean:", round(mean(total)))
print("p(under 400):", p(total < 400))

if (total < 500) @ 0.9 {
  print("safe to approve without a second quote")
} else {
  print("get another quote")
}
```

```text
mean: 398
p(under 400): 0.5315
safe to approve without a second quote
```
