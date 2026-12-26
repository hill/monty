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

type Method = "auto" | "explicit" | "stiff"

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
native fn ode[T, Y, D](
  slope: fn(num[T], Y) -> D,
  from: Y,
  at: num[T][],
  until: (fn(num[T], Y) -> bool)? = nil,
  method: Method = "auto",
  rtol: num = 1e-6,
  atol: num = 1e-9,
  most: num = 100000,
) -> Path[T, Y]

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

type Search = "slopes" | "simplex"

## The parameters at which a cost is least near a start. [low] and [high] bound
## them, as records that may leave parameters out or as one number for all.
##
## "slopes" follows the gradient, which Monty works out from the function
## itself. "simplex" needs none, so it suits a cost that is noisy or has corners.
native fn minimise[P, L, H](
  cost: fn(P) -> num,
  start: P,
  low: L? = nil,
  high: H? = nil,
  by: Search = "slopes",
  most: num = 5000,
) -> Least[P]

## Where between two ends a function is least, by Brent's method. It finds one
## dip, so a function with several needs narrower ends.
native fn lowest[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X]) -> num[X]

native fn _integral[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X], rtol: num, atol: num) -> (num[X*Y], num[X*Y])

## The area under a function between two ends, by adaptive Gauss and Kronrod
## rules. An end may be infinite.
fn integral[X, Y](f: fn(num[X]) -> num[Y], low: num[X], high: num[X], rtol: num = 1e-10, atol: num = 0) -> num[X*Y] {
  return _integral(f, low, high, rtol, atol)[0]
}

## A curve through points.
native type Curve[X, Y]

type Shape = "smooth" | "natural" | "monotone" | "straight"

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
  for i in range(s.power.len()) {
    if s.power[i] > s.power[best] { best = i }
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
