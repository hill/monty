# Inference

`infer` learns what the parameters of a model may be. The priors are a record of distributions, and the model gives a distribution for each thing seen.

```monty
use "infer"

type Trend = {
  start: num,
  slope: num,
  noise: num,
}

let day = [1, 2, 3, 4, 5, 6]
let height = [2.1, 2.9, 4.2, 4.8, 6.1, 6.9]

let priors: Dist[Trend] = {start: gauss(0, 5), slope: gauss(0, 5), noise: infer.half_normal(2)}

fn growth(p: Trend) -> Dist[num][] => day.map(fn(d) => gauss(p.start + p.slope * d, p.noise))

test "a trend" {
  let found = infer.posterior(priors, growth, height)
  let p = infer.trusted(found)
  assert mean(p.slope) near 0.97 within 0.1
  assert (p.slope > 0.5) @ 0.95
  # The parameters stay paired, so a sum of them is right.
  assert sd(p.start + 3.5 * p.slope) < sd(p.start)
}
```

The answer is a `Dist` of the record. When the chains disagree, `params` is missing and `trouble` says so. `summary` has R-hat and the effective sample sizes, and `divergences` counts the draws that went astray.

A prior needs a density. `gauss`, `uniform`, `low to high` and the functions of `infer` have one. Slopes are worked out from the model, so none are written by hand. The same `seed` gives the same answer.

Look at what a model claims before and after it sees anything.

```monty
test "predictions" {
  let before = infer.predictive(priors, growth)
  assert sd(before[0]) > 4
  let p = infer.trusted(infer.posterior(priors, growth, height))
  let top = infer.check(p, growth, height, fn(h) => h.max() ?? 0)
  assert top.p > 0.05 and top.p < 0.95
}
```

`loo` says how well a model predicts what it has not seen, and `compare` ranks rivals with the error of the difference.

```monty
type Flat = {
  level: num,
  noise: num,
}

test "is there a trend at all" {
  let still: Dist[Flat] = {level: gauss(0, 10), noise: infer.half_normal(2)}
  let flat = infer.posterior(still, fn(p: Flat) => day.map(fn(d) => gauss(p.level, p.noise)), height)
  let trend = infer.posterior(priors, growth, height)
  let ranked = infer.compare({trend: infer.loo(trend), flat: infer.loo(flat)})
  assert ranked[0].name == "trend"
  assert ranked[1].behind > 2 * ranked[1].se
}
```

`infer.posterior_from` takes a function that gives the log density of each observation itself. `monty doc infer` lists the rest.
