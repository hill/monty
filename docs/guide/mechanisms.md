---
title: Mechanisms
summary: Solve a model, fit it, weigh what is left unknown, and ask what caused what.
order: 6.6
---

A regression model describes how variables correlate in your data. These four
packages let you write a mechanistic model as an ordinary Monty function and
then simulate, fit, infer, and reason about causality with it.

| Package | Question it helps you answer |
|---|---|
| `solve` | How does this model behave over time or across inputs? |
| `fit` | Which parameter values best match the observed data? |
| `infer` | Which parameter values remain plausible after combining prior knowledge with the data? |
| `cause` | Can you estimate a causal effect from these data under your assumptions? |

## Run a mechanism

`solve.ode` integrates a system of differential equations from a function that
returns the rate of change for each field in the state.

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

Pass `until:` to stop integration when an event occurs. If a system is stiff,
`solve.ode` switches to a stiff solver automatically. The `solve` package also
includes root finding, optimisation, numerical integration, interpolation, and
spectral analysis.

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

`fit.curve` refuses to return parameter estimates that the data cannot
identify. In the example below, `a` and `b` only appear as the product
`a * b`. Because changing both together can produce the exact same curve, the
fit cannot estimate either parameter on its own.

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

Use `fit.compare` to rank competing models by AICc (the corrected Akaike
information criterion).

## Learn from what was seen

`infer.posterior` takes a prior distribution for each parameter and a model
function that returns a distribution for every observation. It returns a
single `Dist` over the entire parameter record. Keeping the parameters in one
record preserves their joint correlation across samples.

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

If the sampling chains fail to converge, `found.params` is `missing`,
`found.trouble` explains the problem, and `infer.trusted(found)` stops the
program instead of letting you use unreliable samples. Use `infer.check` to
compare posterior predictions against your observed data, and use
`infer.compare` to rank competing models by out-of-sample predictive accuracy.

## Ask what caused what

Describe your causal assumptions as a directed graph. The `cause` package then
identifies which variables you need to measure and adjust for to estimate an
effect without bias.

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

The notation `a <-> b` represents an unmeasured common cause between `a` and
`b`. In the smoking example, that unmeasured confounder prevents direct
backdoor adjustment, but you can still identify the causal effect through the
mediating variable `tar` using the frontdoor criterion.

`cause.effect` estimates the causal effect from data and returns an error if
the graph shows that the effect is not identifiable. Remember that the graph
encodes your assumptions. You can use `cause.check` to test the conditional
independences that the graph predicts; data can falsify a causal graph, but
cannot prove that one is correct.

See [`demos/elucidation`](https://github.com/hill/monty/tree/main/demos/elucidation)
for worked examples that combine all four packages.
