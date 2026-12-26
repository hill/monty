# The numerical work a mechanism needs: differential equations, roots, least
# values, areas, curves through points, and frequencies.
#
#     use "solve"
#     type Pot = {temp: num[K]}
#     fn cooling(t: num[s], pot: Pot) -> {temp: num[K/s]} => {temp: 0.01 as num[1/s] * (293K - pot.temp)}
#     let path = solve.ode(cooling, {temp: 373K} as Pot, at: [0s, 60s, 120s])
#     path.last.temp
#
# A state or an unknown is a number, a list of numbers, or a record of either.
# Units are checked wherever a number is taken or given. The one link that is
# not is between a state and its slope, which are two types with the same
# field names.
#
# A solution, a root or an area that did not settle stops the program. A
# search for a least value says whether it settled.

use "math"

## The steps a solution was built from.
native type Steps

## A solution of a differential equation. [end] is how far it went, which is
## short of the last time when `until` came true and [stopped] it, and [last] is
## the state there. [stiff] says that the equations needed the stiff method.
type Path[T, Y] = {
  at: num[T][],
  states: Y[],
  end: num[T],
  last: Y,
  stopped: bool,
  stiff: bool,
  steps: num,
  _run: Steps,
}

type Method = "auto" or "explicit" or "stiff"

## Follows a differential equation from the state it has at the first of the
## times in [at]. [slope] is given a time and a state, and gives a record with
## the same names holding how fast each part changes.
##
## The "explicit" method is Dormand and Prince's of order 5, and the "stiff" one
## is Radau IIA of order 5. "auto" starts with the first and changes to the
## second when the equations need it. Steps are chosen so that each adds an
## error below [rtol] times the state plus [atol].
##
## It stops early at the moment [until] first holds.
native fn ode[T, Y, D](slope: fn(num[T], Y) -> D, from: Y, at: num[T][], until: (fn(num[T], Y) -> bool)? = missing, method: Method = "auto", rtol: num = 1e-6, atol: num = 1e-9, most: num = 100000) -> Path[T, Y]

## The state at any moment the solution covers, between the listed times or on
## them.
native fn state_at[T, Y](path: Path[T, Y], t: num[T]) -> Y

## Where a function crosses zero between two ends at which it has opposite
## signs, by Brent's method.
native fn root[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X]) -> num[X]

## The unknowns that make every number [f] gives zero, by Newton's method from
## a start. It wants as many equations as unknowns.
native fn roots[P, R](f: fn(P) -> R, start: P) -> P

## The end of a search. [trouble] says why when it did not converge, and [at] is
## then only the best point it reached.
type Least[P] = {
  at: P,
  value: num,
  converged: bool,
  rounds: num,
  trouble: str,
}

type Search = "slopes" or "simplex"

## The parameters at which a cost is least near a start. [low] and [high] bound
## them, as records that may leave parameters out or as one number for all.
##
## "slopes" follows the gradient, which Monty works out from the function
## itself. "simplex" needs none, so it suits a cost that is noisy or has corners.
native fn minimise[P, L, H](cost: fn(P) -> num, start: P, low: L? = missing, high: H? = missing, by: Search = "slopes", most: num = 5000) -> Least[P]

## How fast a function changes along each of its parameters, by name. A number
## in a list is called `z[3]`. The slopes are exact to rounding where Monty can
## follow the function's arithmetic, and central differences where it cannot, as
## when the function prints or keeps a count.
native fn gradient[P](f: fn(P) -> num, at: P) -> Map[str, num]

## Where between two ends a function is least, by Brent's method. It finds one
## dip, so a function with several needs narrower ends.
native fn lowest[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X]) -> num[X]

## An end for an integral that has none. Give it a unit with `as`.
let infinity = 1e308 * 10

native fn _integral[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X], rtol: num, atol: num) -> (num[X*Y], num[X*Y])

## The area under a function between two ends, by adaptive Gauss and Kronrod
## rules. An end may be infinite.
fn integral[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X], rtol: num = 1e-10, atol: num = 0) -> num[X*Y] {
  return _integral(f, low, high, rtol, atol)[0]
}

## The cubics that join the points of a curve.
native type Cubics

## A curve through points.
type Curve[X, Y] = {
  x: num[X][],
  y: num[Y][],
  _cubics: Cubics,
}

type Shape = str in ["smooth", "natural", "monotone", "straight"]

## A curve through points that go up along x. "smooth" is the cubic spline whose
## end pieces run on past their first knot, "natural" the one with no bend at the
## ends, "monotone" never overshoots the points, and "straight" joins them with
## lines.
native fn curve[X, Y](x: num[X][], y: num[Y][], shape: Shape = "smooth") -> Curve[X, Y]

## The height of a curve. Outside its points it has none, and stops the program.
native fn at[X, Y](c: Curve[X, Y], x: num[X]) -> num[Y]

## The slope of a curve.
native fn slope[X, Y](c: Curve[X, Y], x: num[X]) -> num[Y/X]

## The area under a curve.
native fn area[X, Y](c: Curve[X, Y], from: num[X], to: num[X]) -> num[X*Y]

## Complex numbers as their real and imaginary parts.
type Waves = {
  re: num[],
  im: num[],
}

## The discrete Fourier transform, of any length.
native fn fft(xs: num[]) -> Waves

## The inverse of [fft], still complex.
native fn ifft(waves: Waves) -> Waves

## How strongly each frequency is present.
type Spectrum = {
  at: num[],
  power: num[],
}

native fn _power(xs: num[], rate: num, window: num) -> Spectrum

## The power density of a signal sampled [rate] times a second, or in whatever
## else the frequencies are to come out in. It averages Hann windows that
## overlap by half, as Welch did, so a longer [window] tells closer frequencies
## apart and a shorter one gives a steadier answer.
fn power(xs: num[], rate: num, window: num = 256) -> Spectrum => _power(xs, rate, window)

## The frequency with the most power.
fn strongest(s: Spectrum) -> num {
  let best = 0
  for i in range(len(s.power)) {
    if s.power[i] > s.power[best] {
      best = i
    }
  }
  return s.at[best]
}

native fn _filter(xs: num[], cut: num, rate: num, order: num, high: bool) -> num[]

## Keeps what is slower than [cut], with a Butterworth filter run both ways so
## that nothing moves in time.
fn low_pass(xs: num[], cut: num, rate: num, order: num = 4) -> num[] => _filter(xs, cut, rate, order, false)

## Keeps what is faster than [cut].
fn high_pass(xs: num[], cut: num, rate: num, order: num = 4) -> num[] => _filter(xs, cut, rate, order, true)

## Keeps what lies between two frequencies.
fn band_pass(xs: num[], low: num, high: num, rate: num, order: num = 4) -> num[] {
  return low_pass(high_pass(xs, low, rate, order), high, rate, order)
}

type _Pair = {
  x: num,
  y: num,
}
type _Decay = {
  k: num,
  from: num,
}

fn _rosenbrock(p: _Pair) -> num => (1 - p.x) * (1 - p.x) + 100 * (p.y - p.x * p.x) * (p.y - p.x * p.x)

fn _left(p: _Decay, method: Method) -> num {
  return ode(fn(t: num, y: num) => -p.k * y, p.from, at: [0, 2], method: method, rtol: 1e-10).last
}

# Reference values from scipy 1.18, `solve_ivp` at rtol 1e-11 or tighter.
test "Robertson's reaction, which is stiff" {
  let slope = fn(t: num, y: num[]) => [
    -0.04 * y[0] + 1e4 * y[1] * y[2],
    0.04 * y[0] - 1e4 * y[1] * y[2] - 3e7 * y[1] * y[1],
    3e7 * y[1] * y[1],
  ]
  let path = ode(slope, [1, 0, 0], at: [0, 40], rtol: 1e-8, atol: 1e-12)
  assert path.stiff
  assert path.last[0] near 0.71582706872 within 1e-7
  assert path.last[1] near 9.185534764577e-6 within 1e-12
}

test "Lotka and Volterra's equations, which are not" {
  let slope = fn(t: num, y: num[]) => [1.5 * y[0] - y[0] * y[1], -3 * y[1] + y[0] * y[1]]
  let path = ode(slope, [10, 5], at: [0, 10], rtol: 1e-10, atol: 1e-12)
  assert not path.stiff
  assert path.last[0] near 0.287212964203 within 1e-8
  assert path.last[1] near 0.449777463506 within 1e-8
}

test "time can run backwards" {
  let there = ode(fn(t: num, y: num) => -y, 1, at: [0, 3], rtol: 1e-10).last
  assert ode(fn(t: num, y: num) => -y, there, at: [3, 0], rtol: 1e-10).last near 1 within 1e-8
}

test "a solution stops where a condition first holds" {
  let fall = ode(fn(t: num, y: num) => -y, 1, at: [0, 1, 10], until: fn(t: num, y: num) => y < 0.1)
  assert fall.stopped
  assert fall.end near 2.302585093 within 1e-5
  assert len(fall.states) == 2
  assert state_at(fall, 2) near 0.1353352832 within 1e-6
}

test "a solution that runs off to infinity is an error" {
  assert fails {
    ode(fn(t: num, y: num) => y * y, 1, at: [0, 2])
  }
}

test "slopes pass through a solution, by either method" {
  for m in ["explicit", "stiff"] as Method[] {
    let g = gradient(fn(p: _Decay) => _left(p, m), {k: 0.7, from: 3})
    assert g["k"] near -6 * 0.2465969639416065 within 1e-7
    assert g["from"] near 0.2465969639416065 within 1e-7
  }
}

test "slopes pass through a root and an area" {
  let g = gradient(fn(p: _Pair) => root(fn(z: num) => z * z - p.x, 0, 9) * integral(fn(z: num) => p.y * z, 0, p.x), {x: 4, y: 3})
  # The function is y * x ** 2.5 / 2.
  assert g["x"] near 30
  assert g["y"] near 16
}

test "a function that keeps a count has slopes too" {
  let calls = 0
  let f = fn(p: _Pair) -> num {
    calls = calls + 1
    return p.x * p.y
  }
  assert gradient(f, {x: 2, y: 5})["x"] near 5 within 1e-8
  assert calls > 1
}

test "roots" {
  assert root(fn(x: num) => x * x - 2, 0, 2) near 1.4142135623730951 within 1e-14
  assert fails {
    root(fn(x: num) => x * x + 1, 0, 2)
  }
  let p = roots(fn(p: _Pair) => [p.x * p.x + p.y - 3, p.x - p.y + 1], {x: 3, y: 1})
  assert p.x near 1
  assert p.y near 2
}

test "Rosenbrock's valley, three ways" {
  let down = minimise(_rosenbrock, {x: -1.2, y: 1})
  assert down.converged
  assert down.at.x near 1 within 1e-6
  let simplex = minimise(_rosenbrock, {x: -1.2, y: 1}, by: "simplex")
  assert simplex.converged
  assert simplex.at.y near 1 within 1e-6
  let held = minimise(_rosenbrock, {x: -1.2, y: 1}, high: {x: 0.5})
  assert held.at.x == 0.5
  assert held.at.y near 0.25 within 1e-6
}

test "a search that runs out of rounds says so" {
  let short = minimise(_rosenbrock, {x: -1.2, y: 1}, most: 3)
  assert not short.converged
  assert short.trouble != ""
}

# scipy 1.18, `minimize_scalar` with bounds.
test "the least of a quartic" {
  assert lowest(fn(x: num) => (x - 2) * x * (x + 2) * (x + 2), 0, 3) near 1.2807764 within 1e-7
}

test "areas with an infinite end or a singular one" {
  assert integral(fn(x: num) => math.exp(-x * x), -infinity, infinity) near 1.7724538509055159 within 1e-12
  assert integral(fn(x: num) => math.log(x) / math.sqrt(x), 0, 1, rtol: 1e-9) near -4 within 1e-7
  assert integral(fn(x: num) => x, 2, 0) near -2
}

# scipy 1.18, `CubicSpline` and `PchipInterpolator`.
test "curves through points" {
  let x = [0, 1, 2.5, 4, 5]
  let y = [1, 3, 2, 5, 4]
  let smooth = curve(x, y)
  assert at(smooth, 1.7) near 2.376471111111111 within 1e-12
  assert slope(smooth, 1.7) near -1.138322222222223 within 1e-12
  assert area(smooth, 0.5, 4.5) near 12.74074074074074 within 1e-12
  assert at(curve(x, y, shape: "natural"), 1.7) near 2.5086152505446626 within 1e-12
  assert at(curve(x, y, shape: "monotone"), 1.7) near 2.5499259259259257 within 1e-12
  assert at(curve(x, y, shape: "straight"), 0.5) near 2
  assert fails {
    at(smooth, 5.1)
  }
}

test "a transform of any length undoes itself" {
  for n in [1, 2, 7, 12, 64] {
    let xs = range(n).map(fn(i) => i * i % 5)
    let back = ifft(fft(xs)).re
    for i in range(n) {
      assert back[i] near xs[i] within 1e-12
    }
  }
}

fn _signal() -> num[] {
  return range(300).map(fn(n) => math.sin(2 * math.pi * 5 * n / 100) + 0.5 * math.cos(2 * math.pi * 20 * n / 100) + 0.01 * n)
}

# scipy 1.18, `signal.welch`.
test "a power spectrum" {
  let s = power(_signal(), rate: 100, window: 64)
  assert s.power[3] near 0.2026287479884 within 1e-12
  assert s.power[13] near 0.0506509217347 within 1e-12
  assert strongest(s) near 4.6875
}

# scipy 1.18, `signal.sosfiltfilt` with `signal.butter`.
test "filters" {
  assert low_pass(_signal(), 10, 100, order: 3)[50] near 0.503968157363 within 1e-10
  assert low_pass(_signal(), 10, 100)[0] near 0.504253790353 within 1e-10
  assert high_pass(_signal(), 10, 100)[150] near 0.499201277955 within 1e-10
}
