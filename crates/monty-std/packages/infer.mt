# Learns what the parameters of a mechanism may be, as distributions.
#
#     use "infer"
#     type Coin = {bias: num}
#     let priors: Dist[Coin] = {bias: infer.beta(1, 1)}
#     let found = infer.posterior(priors, fn(c: Coin) => tosses.map(fn(t) => bernoulli(c.bias)), tosses)
#     let c = infer.trusted(found)
#     (c.bias > 0.5) @ 0.8
#
# A model is an ordinary function. It takes the parameters and gives a
# distribution for each thing that was seen. The priors are a record of
# distributions, one for each parameter or a list of them, and a known number
# stays as it is.
#
# The answer is a `Dist` of the same record, so `c.a - c.b`, `p(c.k > 0.1)` and
# `@` work on it, and what the parameters have to do with each other is kept.
#
# Chains that disagree have not found the answer. `found.params` is then
# missing, and `found.trouble` says why.

use "math"

## What a posterior was made from.
native type Chains

## One parameter. [low] and [high] hold the middle 95%. [rhat] is near 1 when
## the chains agree, and [bulk] and [tail] say how many independent draws the
## middle and the ends are worth. The first four are missing when the chains
## did not mix.
type Row = {
  name: str,
  mean: num?,
  sd: num?,
  low: num?,
  high: num?,
  rhat: num,
  bulk: num,
  tail: num,
}

## What was learnt. [params] is missing unless the chains [mixed]. [trouble]
## may hold a caution even when they did. [unchecked] is the draws whatever
## their state, for finding out what went wrong.
type Posterior[P] = {
  params: Dist[P]?,
  mixed: bool,
  trouble: str[],
  summary: Row[],
  divergences: num,
  draws: num,
  unchecked: Dist[P],
  _made: Chains,
}

native fn _posterior[P, Y](priors: Dist[P], model: fn(P) -> Dist[Y][], seen: Y[], chains: num, draws: num, warmup: num, target: num) -> Posterior[P]

## Learns the parameters from what was seen, with the no-U-turn sampler. Slopes
## come from the model itself, so none are written by hand.
##
## [target] nearer to 1 takes smaller steps, which is the first thing to try when
## draws diverge. The same seed gives the same answer.
fn posterior[P, Y](priors: Dist[P], model: fn(P) -> Dist[Y][], seen: Y[], chains: num = 4, draws: num = 1000, warmup: num = 1000, target: num = 0.8) -> Posterior[P] {
  return _posterior(priors, model, seen, chains, draws, warmup, target)
}

native fn _posterior_from[P](priors: Dist[P], logs: fn(P) -> num[], chains: num, draws: num, warmup: num, target: num) -> Posterior[P]

## As [posterior], for a likelihood that no named distribution gives. [logs]
## gives the log density of each observation, the data being inside it.
fn posterior_from[P](priors: Dist[P], logs: fn(P) -> num[], chains: num = 4, draws: num = 1000, warmup: num = 1000, target: num = 0.8) -> Posterior[P] {
  return _posterior_from(priors, logs, chains, draws, warmup, target)
}

## The parameters, or a stop with the reason there are none to trust.
fn trusted[P](found: Posterior[P]) -> Dist[P] {
  let p = found.params
  if p == missing {
    fail(found.trouble.join(". "))
  }
  return p
}

## What the model would make of these parameters, as whole data sets. With the
## priors it shows what they claim before anything is seen. With a posterior it
## shows data that should look like the real ones. `d[3]` is the fourth thing
## seen.
native fn predictive[P, Y](params: Dist[P], model: fn(P) -> Dist[Y][]) -> Dist[Y[]]

## One feature of the data beside what the model makes of it. [p] is how often
## the model's data have at least as much of it, so near 0 or 1 the model
## misses that feature.
type Check = {
  seen: num,
  replicated: Dist[num],
  p: num,
}

## Compares a feature of the data, such as its largest value, with the same
## feature of data the model makes.
fn check[P, Y](params: Dist[P], model: fn(P) -> Dist[Y][], seen: Y[], feature: fn(Y[]) -> num) -> Check {
  let real = feature(seen)
  let made = predictive(params, model).map(feature)
  return {seen: real, replicated: made, p: (p(made > real) + p(made >= real)) / 2}
}

## How well a model predicts an observation it has not seen, summed over all of
## them, by leaving each out with Pareto smoothed importance sampling. [elpd] is
## the expected log density, higher being better, [se] its standard error, and
## [effective] about how many parameters the data had to spend. A [k] above 0.7
## marks an observation that this cannot leave out.
type Loo = {
  elpd: num,
  se: num,
  effective: num,
  each: Column[num],
  k: Column[num],
  trouble: str[],
}

native fn loo[P](found: Posterior[P]) -> Loo

## One model among rivals. [behind] is how much worse it predicts than the
## best, and [se] the standard error of that difference. A difference of less
## than about 4, or under twice its error, settles nothing.
type Rival = {
  name: str,
  elpd: num,
  behind: num,
  se: num,
  settled: bool,
  trouble: str[],
}

## Ranks models of the same data by how well they predict, best first. Give
## the [loo] of each by name. The error of a difference comes from the
## observations in pairs, so it is smaller than the errors of the two would
## suggest.
fn compare(models: Map[str, Loo]) -> Rival[] {
  if len(models) < 2 {
    fail("a comparison needs at least two models")
  }
  let order = models.keys().sort(by: fn(k) => models[k].elpd, desc: true)
  let best = models[order[0]]
  let n = len(best.each)
  return order.map(fn(name) -> Rival {
    let m = models[name]
    if len(m.each) != n {
      fail("the models saw different numbers of observations")
    }
    let gaps = range(n).map(fn(i) => best.each[i] - m.each[i])
    let middle = gaps.sum() / n
    let spread = gaps.map(fn(g) => (g - middle) * (g - middle)).sum() / max(n - 1, 1)
    let se = math.sqrt(n * spread)
    let behind = best.elpd - m.elpd
    return {name: name, elpd: m.elpd, behind: behind, se: se, settled: behind > 4 and behind > 2 * se, trouble: m.trouble}
  })
}

# Distributions, to use as priors and in models. A spread is a standard
# deviation, and a parameter with a unit gives a distribution with one.

## The logarithm is normal with this mean and spread. `low to high` is the same
## family from its 90% range.
native fn log_normal(mu: num, sigma: num) -> Dist[num]

## A normal about 0 with only its upper half, for a spread that is probably
## small.
native fn half_normal[U](sigma: num[U]) -> Dist[num[U]]

## As [half_normal] with a long tail, for a spread that might be large.
native fn half_cauchy[U](scale: num[U]) -> Dist[num[U]]

## The wait for something that happens at a steady rate.
native fn exponential[U](mean: num[U]) -> Dist[num[U]]

## The mean is `shape * scale`.
native fn gamma[U](shape: num, scale: num[U]) -> Dist[num[U]]

## A share between 0 and 1, as after `a - 1` hits and `b - 1` misses.
native fn beta(a: num, b: num) -> Dist[num]

## A normal with heavier tails, which an outlier pulls on less.
native fn student_t[U](df: num, mu: num[U], sigma: num[U]) -> Dist[num[U]]

## How many events, when they come independently.
native fn poisson(mean: num) -> Dist[num]

## How many hits in n tries.
native fn binomial(n: num, p: num) -> Dist[num]

## A count more spread out than [poisson]. The variance is
## `mean + mean * mean / shape`.
native fn negative_binomial(mean: num, shape: num) -> Dist[num]

type _Bias = {
  bias: num,
}
type _Schools = {
  mu: num,
  tau: num,
  z: num[],
}
type _Mean = {
  mu: num,
}

test "a proportion has the posterior that algebra gives" {
  let tosses = [true, true, false, true, true, true, false, true, true, false]
  let priors: Dist[_Bias] = {bias: beta(1, 1)}
  let found = posterior(priors, fn(c: _Bias) => tosses.map(fn(t) => bernoulli(c.bias)), tosses, draws: 4000)
  let c = trusted(found)
  # Beta(8, 4), with variance 8 * 4 / (12 * 12 * 13).
  assert mean(c.bias) near 8 / 12 within 0.01
  assert sd(c.bias) near (32 / 1872) ** 0.5 within 0.01
  assert (c.bias > 0.5) @ 0.8
}

test "eight schools match the reference posterior" {
  # posteriordb, eight_schools_noncentered. mu 4.4105, tau 3.6021 and the first
  # school's effect 6.1505.
  let y = [28, 8, -3, 7, -1, 1, 18, 12]
  let sigma = [15, 10, 16, 11, 9, 11, 10, 18]
  let priors: Dist[_Schools] = {mu: gauss(0, 5), tau: half_cauchy(5), z: range(8).map(fn(i) => gauss(0, 1))}
  let model = fn(s: _Schools) => range(8).map(fn(i) => gauss(s.mu + s.tau * s.z[i], sigma[i]))
  let found = posterior(priors, model, y, draws: 5000, target: 0.95)
  assert found.mixed
  assert found.summary[0].mean ?? 0 near 4.4105 within 0.15
  assert found.summary[1].mean ?? 0 near 3.6021 within 0.15
  let s = trusted(found)
  assert mean(s.mu + s.tau * s.z[0]) near 6.1505 within 0.5
}

test "leaving one out matches the exact answer" {
  # A mean with a known spread of 1 and a prior of gauss(0, 10). Without y[i]
  # the prediction of it is normal, so its density is known exactly.
  let y = [1.2, 0.3, 2.1, 1.7, 0.4, 1.1, 0.8, 3, 1.5, 0.2, 1, 1.9]
  let priors: Dist[_Mean] = {mu: gauss(0, 10)}
  let found = posterior(priors, fn(m: _Mean) => y.map(fn(v) => gauss(m.mu, 1)), y, draws: 4000)
  let exact = y.map(fn(v) -> num {
    let precision = len(y) - 1 + 0.01
    let middle = (y.sum() - v) / precision
    let spread = 1 + 1 / precision
    return -0.5 * math.log(2 * math.pi * spread) - (v - middle) * (v - middle) / (2 * spread)
  })
  let l = loo(found)
  assert l.elpd near exact.sum() within 0.05
  assert l.each[7] near exact[7] within 0.03
  assert l.trouble == []
}

test "chains that find different answers give none" {
  let priors: Dist[_Mean] = {mu: gauss(0, 10)}
  let seen = range(20).map(fn(i) => 5)
  let found = posterior(priors, fn(m: _Mean) => seen.map(fn(i) => gauss(abs(m.mu), 0.5)), seen, chains: 8)
  assert found.params == missing
  assert not found.mixed
  assert "disagree about mu" in found.trouble.join(" ")
  assert found.summary[0].mean == missing
  assert fails {
    trusted(found)
  }
  assert fails {
    loo(found)
  }
}

test "a model that keeps a count is sampled by calls" {
  let calls = 0
  let priors: Dist[_Mean] = {mu: gauss(0, 10)}
  let model = fn(m: _Mean) -> Dist[num][] {
    calls = calls + 1
    return [gauss(m.mu, 1)]
  }
  let c = trusted(posterior(priors, model, [2], draws: 1000))
  assert mean(c.mu) near 2 / 1.01 within 0.1
  assert calls > 5000
}

test "a likelihood of its own agrees with a named one" {
  let y = [0.5, 1.5, 2.5]
  let priors: Dist[_Mean] = {mu: gauss(0, 10)}
  let logs = fn(m: _Mean) => y.map(fn(v) => -0.5 * (v - m.mu) * (v - m.mu))
  assert mean(trusted(posterior_from(priors, logs, draws: 3000)).mu) near 1.5 within 0.05
}

test "better models come first, with the error of the difference" {
  let x = range(30)
  let y = x.map(fn(x) => 1 + 0.5 * x + math.sin(x * 7))
  type Line = {
    a: num,
    b: num,
    s: num,
  }
  let straight: Dist[Line] = {a: gauss(0, 10), b: gauss(0, 10), s: half_normal(5)}
  let flat: Dist[Line] = {a: gauss(0, 10), b: 0, s: half_normal(5)}
  let model = fn(l: Line) => x.map(fn(x) => gauss(l.a + l.b * x, l.s))
  let ranked = compare({straight: loo(posterior(straight, model, y)), flat: loo(posterior(flat, model, y))})
  assert ranked.map(fn(r) => r.name) == ["straight", "flat"]
  assert ranked[0].behind == 0 and ranked[1].settled
}

test "a check finds a feature that the model cannot make" {
  let seen = [0, 0, 0, 0, 0, 0, 12, 0, 0, 0]
  let priors: Dist[_Mean] = {mu: exponential(5)}
  let model = fn(m: _Mean) => seen.map(fn(i) => poisson(m.mu))
  let c = trusted(posterior(priors, model, seen))
  assert check(c, model, seen, fn(d) => d.max() ?? 0).p < 0.01
  assert abs(check(c, model, seen, fn(d) => d.sum()).p - 0.5) < 0.2
}

test "mistakes in a model are told plainly" {
  let seen = [1, 2]
  let counts: Dist[_Mean] = {mu: poisson(3)}
  assert fails {
    posterior(counts, fn(m: _Mean) => seen.map(fn(i) => gauss(m.mu, 1)), seen)
  }
  let priors: Dist[_Mean] = {mu: gauss(0, 1)}
  assert fails {
    posterior(priors, fn(m: _Mean) => [gauss(m.mu, 1)], seen)
  }
  assert fails {
    posterior(priors, fn(m: _Mean) => seen.map(fn(i) => uniform(5, 6)), seen)
  }
}
