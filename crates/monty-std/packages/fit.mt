# Fits a mechanism to data, and says when the data cannot settle it.
#
#     use "fit"
#     type Decay = {half_life: num, start: num}
#     let found = fit.curve(fn(p: Decay, t: num) => p.start * math.pow(0.5, t / p.half_life),
#                           times, counts, {half_life: 3, start: 100})
#     let p = fit.trusted(found)
#     print(p.half_life)
#
# The model is an ordinary function whose first argument is a record of named
# parameters. A state from `solve` can be part of it.
#
# A fit that did not converge has no parameters to give, and neither has one
# where the data leave some parameter free. `found.params` is then missing and
# `found.trouble` says why. [trusted] gives the parameters or stops the program
# with that reason.

use "math"

## What a fit was made from.
native type Fitting

## One parameter with the interval the data allow it. [value] is missing when
## the data do not pin it down, and so is an end that goes on for ever. An end
## that is one of the bounds given to the fit is that bound.
type Estimate = {
  name: str,
  value: num?,
  low: num?,
  high: num?,
  level: num,
}

## A fit. [params] is missing unless the fit converged and every parameter is
## pinned down, and [trouble] says what went wrong. [reached] is where the
## search stopped, which is an estimate only when [params] is there.
##
## [spread] is the standard deviation of the residuals, or how many times the
## stated errors they are when those were given. [autocorrelation] is how alike
## each residual is to the one before. Far from 0, in rows that follow each other,
## it says that the model misses something and the intervals are too narrow. A
## likelihood fit has none of these. [fitted] counts what was
## estimated, the spread included.
type Fit[P] = {
  params: P?,
  estimates: Estimate[],
  converged: bool,
  trouble: str[],
  reached: P,
  residuals: Column[num],
  autocorrelation: num?,
  spread: num?,
  log_likelihood: num,
  count: num,
  fitted: num,
  cost: num,
  _made: Fitting,
}

native fn _series[P, Y, L, H](model: fn(P) -> num[Y][], y: num[Y][], start: P, sd: num[Y][]?, low: L?, high: H?, level: num, tries: num, most: num) -> Fit[P]

native fn _likelihood[P, Y, L, H](model: fn(P) -> Dist[Y][], seen: Y[], start: P, low: L?, high: H?, level: num, tries: num, most: num) -> Fit[P]

## Fits a curve by least squares. The model gives y for one x.
##
## [low] and [high] bound the parameters, as records that may leave some out or
## as one number for all. [sd] is the known error of each y, without which the
## errors are taken as equal and estimated from the residuals. The search starts
## from [tries] places, the first being [start], and keeps the best end, since a
## model may have more than one valley.
##
## The intervals come from profile likelihoods, so they need not be symmetric.
fn curve[P, X, Y, L, H](model: fn(P, X) -> num[Y], x: X[], y: num[Y][], start: P, sd: num[Y][]? = missing, low: L? = missing, high: H? = missing, level: num = 0.95, tries: num = 5, most: num = 1000) -> Fit[P] {
  if len(x) != len(y) {
    fail("there are ${len(x)} values of x and ${len(y)} of y")
  }
  return _series(fn(p: P) => x.map(fn(at) => model(p, at)), y, start, sd, low, high, level, tries, most)
}

## As [curve], for a model that gives every y at once. A differential equation
## is solved once for all its times this way.
fn series[P, Y, L, H](model: fn(P) -> num[Y][], y: num[Y][], start: P, sd: num[Y][]? = missing, low: L? = missing, high: H? = missing, level: num = 0.95, tries: num = 5, most: num = 1000) -> Fit[P] {
  return _series(model, y, start, sd, low, high, level, tries, most)
}

## Fits by maximum likelihood. The model gives a distribution for each thing
## seen, such as `gauss(m, s)` or `infer.poisson(m)`, and one of its parameters
## may be the size of the noise.
fn likelihood[P, Y, L, H](model: fn(P) -> Dist[Y][], seen: Y[], start: P, low: L? = missing, high: H? = missing, level: num = 0.95, tries: num = 5, most: num = 1000) -> Fit[P] {
  return _likelihood(model, seen, start, low, high, level, tries, most)
}

## The parameters, or a stop with the reason there are none to trust.
fn trusted[P](f: Fit[P]) -> P {
  let p = f.params
  if p == missing {
    fail(f.trouble.join(", and "))
  }
  return p
}

## The estimate of one parameter by name.
fn estimate[P](f: Fit[P], name: str) -> Estimate {
  for e in f.estimates {
    if e.name == name {
      return e
    }
  }
  let names = f.estimates.map(fn(e) => e.name).join(", ")
  fail("the fit has no parameter '${name}', only ${names}")
}

## How much worse the fit gets as one parameter is moved and the others make
## up for it as well as they can. A [rise] of 1 is where the interval ends. A
## curve that never gets there belongs to a parameter the data do not pin down.
type Profile = {
  name: str,
  at: num[],
  rise: num[],
}

native fn _profile[P](f: Fit[P], name: str, points: num) -> Profile

## The profile of one parameter, to plot or to read.
fn profile[P](f: Fit[P], name: str, points: num = 41) -> Profile => _profile(f, name, points)

## Akaike's criterion, corrected for a small sample. Lower is better, and only
## fits to the same data compare.
fn aicc[P](f: Fit[P]) -> num {
  let k = f.fitted
  if f.count - k - 1 <= 0 {
    fail("${f.count} observations are too few to compare a model that fits ${k} numbers")
  }
  return 2 * k - 2 * f.log_likelihood + 2 * k * (k + 1) / (f.count - k - 1)
}

## One mechanism among rivals. [behind] is how far its AICc is above the best,
## and [weight] the share of the evidence it holds if one of them is right.
type Rival = {
  name: str,
  aicc: num,
  behind: num,
  weight: num,
}

## Weighs fits to the same data against each other, best first. Give the
## [aicc] of each by name, as `{michaelis: fit.aicc(a), hill: fit.aicc(b)}`. A
## weight says nothing about whether any of them is right, so look at the
## residuals too.
fn compare(scores: Map[str, num]) -> Rival[] {
  if len(scores) < 2 {
    fail("a comparison needs at least two fits")
  }
  let best = scores.values().min() ?? 0
  let total = scores.values().map(fn(s) => math.exp((best - s) / 2)).sum()
  let all = scores.keys().map(fn(k) => {
    name: k,
    aicc: scores[k],
    behind: scores[k] - best,
    weight: math.exp((best - scores[k]) / 2) / total,
  })
  return all.sort(by: fn(r) => r.aicc)
}

native fn _chi_squared_upper(x: num, df: num) -> num
native fn _f_upper(x: num, d1: num, d2: num) -> num

## The p-value for a larger model over a smaller one that it contains. Small
## means that the extra parameters earn their place. Least squares with an
## unknown spread takes an F test, and anything else a likelihood ratio.
fn earns_its_place[P, Q](large: Fit[P], small: Fit[Q]) -> num {
  let extra = large.fitted - small.fitted
  if large.count != small.count {
    fail("the two fits are to different data")
  }
  if extra <= 0 {
    fail("the first model has to have more parameters than the second")
  }
  if len(large.residuals) > 0 and large.fitted > len(large.estimates) {
    let free = large.count - len(large.estimates)
    return _f_upper((small.cost - large.cost) / extra / (large.cost / free), extra, free)
  }
  return _chi_squared_upper(max(small.cost - large.cost, 0), extra)
}

type _B2 = {
  b1: num,
  b2: num,
}
type _B3 = {
  b1: num,
  b2: num,
  b3: num,
}
type _B4 = {
  b1: num,
  b2: num,
  b3: num,
  b4: num,
}

let _misra_x = [77.6, 114.9, 141.1, 190.8, 239.9, 289, 332.8, 378.4, 434.8, 477.3, 536.8, 593.1, 689.1, 760]
let _misra_y = [10.07, 14.73, 17.94, 23.93, 29.61, 35.18, 40.02, 44.82, 50.76, 55.05, 61.01, 66.4, 75.47, 81.78]

fn _misra(p: _B2, x: num) -> num => p.b1 * (1 - math.exp(-p.b2 * x))

# NIST's Statistical Reference Datasets for nonlinear regression, with the
# certified values, https://www.itl.nist.gov/div898/strd/nls/nls_main.shtml
test "NIST Misra1a, from both starts" {
  for start in [{b1: 500, b2: 0.0001}, {b1: 250, b2: 0.0005}] as _B2[] {
    let f = curve(_misra, _misra_x, _misra_y, start)
    let p = trusted(f)
    assert p.b1 near 238.94212918 within 1e-5
    assert p.b2 near 5.5015643181e-4 within 1e-11
    assert f.cost near 0.12455138894 within 1e-10
  }
}

test "NIST MGH09, from both starts" {
  let x = [4, 2, 1, 0.5, 0.25, 0.167, 0.125, 0.1, 0.0833, 0.0714, 0.0625]
  let y = [0.1957, 0.1947, 0.1735, 0.16, 0.0844, 0.0627, 0.0456, 0.0342, 0.0323, 0.0235, 0.0246]
  for start in [{b1: 25, b2: 39, b3: 41.5, b4: 39}, {b1: 0.25, b2: 0.39, b3: 0.415, b4: 0.39}] as _B4[] {
    let f = curve(fn(p: _B4, x: num) => p.b1 * (x * x + x * p.b2) / (x * x + x * p.b3 + p.b4), x, y, start)
    assert f.reached.b1 near 0.19280693458 within 1e-6
    assert f.reached.b2 near 0.19128232873 within 1e-6
    assert f.reached.b3 near 0.12305650693 within 1e-6
    assert f.reached.b4 near 0.13606233068 within 1e-6
    assert f.cost near 3.0750560385e-4 within 1e-12
  }
}

test "NIST BoxBOD, whose first start leads to another valley" {
  let x = [1, 2, 3, 5, 7, 10]
  let y = [109, 149, 149, 191, 213, 224]
  let p = trusted(curve(_misra, x, y, {b1: 1, b2: 1}))
  assert p.b1 near 213.80940889 within 1e-4
  assert p.b2 near 0.54723748542 within 1e-7
  # One try ends in a valley where the rate can be anything, and says so.
  let lost = curve(_misra, x, y, {b1: 1, b2: 1}, tries: 1)
  if lost.params != missing {
    assert lost.params.b1 near p.b1 within 1e-3
  }
}

test "NIST MGH10, which gives an answer or a reason" {
  let x = range(50, 130, 5)
  let y = [34780, 28610, 23650, 19630, 16370, 13720, 11540, 9744, 8261, 7030, 6005, 5147, 4427, 3820, 3307, 2872]
  let model = fn(p: _B3, x: num) => p.b1 * math.exp(p.b2 / (x + p.b3))
  let p = trusted(curve(model, x, y, {b1: 0.02, b2: 4000, b3: 250}))
  assert p.b2 near 6181.3463463 within 1e-3
  let far = curve(model, x, y, {b1: 2, b2: 400000, b3: 25000}, tries: 1)
  assert far.params == missing
  assert len(far.trouble) > 0
}

# Worked out with scipy 1.18, by `brentq` on the summed squares minimised over
# the other parameter, against `t.ppf(0.975, 12)`.
test "an interval is the profile's" {
  let f = curve(_misra, _misra_x, _misra_y, {b1: 250, b2: 0.0005})
  let b1 = estimate(f, "b1")
  assert b1.low ?? 0 near 233.1953 within 1e-3
  assert b1.high ?? 0 near 245.0174 within 1e-3
  let along = profile(f, "b1", points: 5)
  assert along.rise[0] > 1
  assert along.rise[2] < 0.1
}

test "two parameters that only appear as a product are both refused" {
  let y = [9.8, 6.2, 3.6, 2.3, 1.2, 0.9]
  let f = curve(fn(p: {a: num, b: num, k: num}, t: num) => p.a * p.b * math.exp(-p.k * t), range(6), y, {a: 2, b: 3, k: 0.3})
  assert f.converged
  assert f.params == missing
  assert estimate(f, "a").value == missing
  assert estimate(f, "b").high == missing
  assert estimate(f, "k").value != missing
  assert fails {
    trusted(f)
  }
}

test "a rate the data only bound from one side has one end" {
  # Everything had happened by the first measurement.
  let f = curve(_misra, [1, 2, 3, 4, 5], [10.02, 9.97, 10.01, 9.99, 10.03], {b1: 9, b2: 3}, low: 0)
  let rate = estimate(f, "b2")
  assert rate.value == missing
  assert rate.low ?? 0 > 2
  assert rate.high == missing
  assert estimate(f, "b1").value != missing
}

test "a likelihood agrees with least squares when the noise is known" {
  let sd = _misra_y.map(fn(y) => 0.1)
  let a = curve(_misra, _misra_x, _misra_y, {b1: 250, b2: 0.0005}, sd: sd)
  let b = likelihood(fn(p: _B2) => _misra_x.map(fn(x) => gauss(_misra(p, x), 0.1)), _misra_y, {b1: 250, b2: 0.0005})
  assert trusted(a).b1 near trusted(b).b1 within 1e-3
  assert a.log_likelihood near b.log_likelihood within 1e-7
  assert estimate(a, "b1").low ?? 0 near estimate(b, "b1").low ?? 1 within 1e-2
}

test "a rival that bends the wrong way loses" {
  let line = curve(fn(p: _B2, x: num) => p.b1 + p.b2 * x, _misra_x, _misra_y, {b1: 0, b2: 0.1})
  let right = curve(_misra, _misra_x, _misra_y, {b1: 250, b2: 0.0005})
  let ranked = compare({line: aicc(line), saturating: aicc(right)})
  assert ranked[0].name == "saturating"
  assert ranked[0].weight > 0.999
  assert line.autocorrelation ?? 0 > 0.4
  let bent = curve(fn(p: _B3, x: num) => p.b1 + p.b2 * x + p.b3 * x * x, _misra_x, _misra_y, {b1: 0, b2: 0.1, b3: 0})
  assert earns_its_place(bent, line) < 1e-6
}

test "a fit repeats exactly" {
  let once = fn() {
    seed(3)
    return curve(_misra, _misra_x, _misra_y, {b1: 1, b2: 1}).reached.b1
  }
  assert once() == once()
}
