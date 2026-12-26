---
title: Mechanisms
summary: Solve a model, fit it, weigh what is left unknown, and ask what caused what.
order: 6.6
---

A regression says how two things move together. These four packages work with a
model of how something happens, written as an ordinary function.

| Package | Answers |
|---|---|
| `solve` | What does this mechanism do? |
| `fit` | Which parameters bring it nearest to the data? |
| `infer` | What may the parameters be, given what was known before? |
| `cause` | Can these data say what the effect is at all? |

## Run a mechanism

`solve.ode` takes the rate of change of each part of a state.

```monty
use "solve"

type Village = {well: num, ill: num}

fn change(day: num, v: Village) -> Village {
  let caught = 0.5 * v.well * v.ill / 1000
  return {well: -caught, ill: caught - 0.1 * v.ill}
}

let run = solve.ode(change, {well: 999, ill: 1}, range(0, 101))
print(round(run.last.well), "were never ill")
print(round(run.states.map(fn(v) => v.ill).max() ?? 0), "ill at the worst")
```

```text
7 were never ill
478 ill at the worst
```

`until:` stops at an event, and a stiff equation gets a stiff method by itself.
The package also has roots, least values, areas, curves through points and
spectra.

## Fit it to data

```monty
use "fit"
use "math"

type Decay = {start: num, rate: num}

let times = [0, 1, 2, 3, 4, 5, 6, 7]
let counts = [101, 74, 52, 42, 28, 22, 15, 12]

let found = fit.curve(fn(p: Decay, t: num) => p.start * math.exp(-p.rate * t), times, counts, {start: 50, rate: 1})
let rate = fit.estimate(found, "rate")
print(round(rate.value ?? 0, 3), "from", round(rate.low ?? 0, 3), "to", round(rate.high ?? 0, 3))
```

```text
0.311 from 0.294 to 0.328
```

A fit gives no number that the data do not support. Here `a` and `b` only ever
act together, so neither can be known.

```monty
use "fit"
use "math"

type Tangled = {a: num, b: num, rate: num}

let times = [0, 1, 2, 3, 4, 5, 6, 7]
let counts = [101, 74, 52, 42, 28, 22, 15, 12]

let found = fit.curve(fn(p: Tangled, t: num) => p.a * p.b * math.exp(-p.rate * t), times, counts, {a: 10, b: 10, rate: 0.5})
print(found.params)
for line in found.trouble { print(line) }
```

```text
missing
the data do not pin down a, b
a, b can change together and leave the fit as it is
```

`fit.compare` ranks rival mechanisms by AICc.

## Learn from what was seen

`infer.posterior` takes a prior for each parameter and a function that gives a
distribution for each observation. The answer is a `Dist` of the whole record, so
the parameters stay paired.

```monty
use "infer"

type Trend = {start: num, slope: num, noise: num}

let day = [1, 2, 3, 4, 5, 6]
let height = [2.1, 2.9, 4.2, 4.8, 6.1, 6.9]
let priors: Dist[Trend] = {start: gauss(0, 5), slope: gauss(0, 5), noise: infer.half_normal(2)}

seed(1)
let found = infer.posterior(priors, fn(p: Trend) => day.map(fn(d) => gauss(p.start + p.slope * d, p.noise)), height)
let p = infer.trusted(found)
print(round(mean(p.slope), 1))
if (p.slope > 0.5) @ 0.95 { print("it grows by more than half a unit a day") }
```

```text
1
it grows by more than half a unit a day
```

When the chains disagree, `params` is missing, `trouble` says why, and `trusted`
stops the program. `infer.check` compares the model's own predictions with the
data, and `infer.compare` ranks rivals by how well they predict what they have
not seen.

## Ask what caused what

Draw what you believe causes what. `cause` then says which measurements an
honest answer needs.

```monty
use "cause"

let stones = cause.graph("size -> surgery, size -> cured, surgery -> cured")
print(cause.adjustments(stones, "surgery", "cured"))

let smoking = cause.graph("smoking <-> cancer, smoking -> tar -> cancer")
print(cause.adjustments(smoking, "smoking", "cancer"))
print(cause.frontdoor(smoking, "smoking", "cancer"))
```

```text
[["size"]]
[]
["tar"]
```

`a <-> b` stands for a common cause that nobody measured. With one between
smoking and cancer, no adjustment is enough, but the path through tar still
gives an answer.

`cause.effect` estimates the effect from data, and refuses when the graph says it
cannot be had. The graph is your claim. `cause.check` tests what it implies, and
data can refute a graph but never prove one.

[`demos/elucidation`](https://github.com/hill/monty/tree/main/demos/elucidation)
puts the four to work on real questions.
