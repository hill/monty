# Fitting

`fit` finds the parameters of a mechanism that bring it nearest to data. The model is an ordinary function, and its parameters are a record.

```monty
use "fit"
use "math"

type Decay = {
  start: num,
  rate: num,
}

let times = [0, 1, 2, 3, 4, 5, 6, 7]
let counts = [101, 74, 52, 42, 28, 22, 15, 12]

fn decay(p: Decay, t: num) -> num => p.start * math.exp(-p.rate * t)

test "a decay" {
  let found = fit.curve(decay, times, counts, {start: 50, rate: 1})
  let p = fit.trusted(found)
  assert p.rate near 0.3 within 0.02
  let e = fit.estimate(found, "rate")
  assert e.low ?? 0 < 0.3 and 0.3 < e.high ?? 0
}
```

A fit never gives a number that the data do not support. When it did not converge, or some parameter could be anything, `params` is missing and `trouble` says why.

```monty
test "two parameters that only act together" {
  let found = fit.curve(
    fn(p: {a: num, b: num, rate: num}, t: num) => p.a * p.b * math.exp(-p.rate * t),
    times, counts, {a: 10, b: 10, rate: 0.5},
  )
  assert found.params == missing
  assert "do not pin down a, b" in found.trouble.join(" ")
  # The rate is known all the same.
  assert fit.estimate(found, "rate").value ?? 0 near 0.3 within 0.02
}
```

Compare rival mechanisms by AICc, and look at the residuals before believing the winner.

```monty
test "a decay or a line" {
  let curved = fit.curve(decay, times, counts, {start: 50, rate: 1})
  let straight = fit.curve(fn(p: {a: num, b: num}, t: num) => p.a + p.b * t, times, counts, {a: 0, b: 0})
  let ranked = fit.compare({curved: fit.aicc(curved), straight: fit.aicc(straight)})
  assert ranked[0].name == "curved" and ranked[0].weight > 0.99
}
```

- `fit.series` takes a model that gives every value at once, such as one that solves an equation.
- `fit.likelihood` takes a model that gives a distribution for each value, such as `infer.poisson(m)`.
- `fit.profile` shows how the fit worsens as one parameter moves.

`monty doc fit` lists the rest.
