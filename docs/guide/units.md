---
title: Units
summary: Numbers that know whether they are metres or millimetres.
order: 5.7
---

Put a unit in brackets after `num`. Arithmetic works out the unit of the
answer.

```monty
let far: num[m] = 12
let took: num[s] = 4
let speed: num[m/s] = far / took
print(speed)
```

```text
3
```

Any name is a unit, and nothing declares one. The checker compares names, so
`m` and `mm` have nothing to do with each other until you relate them.

```monty-error
let reach: num[m] = 1.2
let gap: num[mm] = 40
print(reach - gap)
```

```text
error (line 3, col 13): cannot - num[m] and num[mm]
  try: multiply by a rate, let per: num[m/mm] = ...
```

A conversion is an ordinary number whose unit is a rate.

```monty
let reach: num[m] = 1.2
let gap: num[mm] = 40
let per: num[m/mm] = 0.001
print(reach - gap * per)
```

```text
1.16
```

## Where a bare number is allowed

A number takes a unit from an annotation beside it. An argument does not,
because the unit is out of sight in the function's signature.

```monty-error
fn tilt(angle: num[rad]) -> num[rad] {
  return angle / 2
}
tilt(90)
```

```text
error (line 4, col 6): argument wants num[rad], got num
  try: 90 as num[rad]
```

`as` puts a unit on, and takes it off for a function such as `math.sin` that
wants a plain number. It never turns one unit into another. Zero needs no
unit.

```monty
use "math"

let angle = 0.5 as num[rad]
print(angle > 0, round(math.sin(angle as num), 3))
```

```text
true 0.479
```

## Any unit

A type parameter in the brackets stands for whichever unit the caller has.

```monty
fn middle[U](low: num[U], high: num[U]) -> num[U] {
  return low + (high - low) / 2
}

let t = Table({x: [1, 2, 6]}) as Table[{x: num[m]}]
let half: num[m] = middle(t.x[0], t.x[2])
print(half, t.x.mean())
```

```text
3.5 3
```

A unit is checked before the run and is gone by the time the program starts.
Data read from a file gets the unit its type claims, and nothing can check
that claim.
