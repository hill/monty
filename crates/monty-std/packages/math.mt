# The arithmetic the operators do not cover: powers, roots, logs and
# trigonometry. Angles are in radians, as everywhere else.
#
#     use "math"
#     math.pow(2, 10)
#     math.sqrt(2)
#
# The native half is what has no short definition in monty: pow, sqrt, exp,
# log, the circular functions, and the gamma and error functions. Everything
# else is written from those.

## x raised to the power y. A negative x with a fractional y has no real
## answer and stops the program.
native fn pow(x: num, y: num) -> num

## The square root. A negative x stops the program.
native fn sqrt(x: num) -> num

## e raised to x.
native fn exp(x: num) -> num

## The natural logarithm. Zero and below stop the program.
native fn log(x: num) -> num

## The natural logarithm of 1 + x, accurate for an x too small to survive the
## addition.
native fn log1p(x: num) -> num

## e raised to x, less 1, accurate for a small x.
native fn expm1(x: num) -> num

## The sine of an angle in radians.
native fn sin(x: num) -> num

## The cosine of an angle in radians.
native fn cos(x: num) -> num

## The angle whose sine is x, from -pi/2 to pi/2.
native fn asin(x: num) -> num

## The angle whose cosine is x, from 0 to pi.
native fn acos(x: num) -> num

## The angle whose tangent is x, from -pi/2 to pi/2.
native fn atan(x: num) -> num

## The angle of the point (x, y) from the positive x axis, from -pi to pi.
## Two arguments rather than a ratio, so the quadrant is known.
native fn atan2(y: num, x: num) -> num

## The hyperbolic sine.
native fn sinh(x: num) -> num

## The hyperbolic cosine.
native fn cosh(x: num) -> num

## The hyperbolic tangent, between -1 and 1.
native fn tanh(x: num) -> num

## The x whose [sinh] is this.
native fn asinh(x: num) -> num

## The x of 0 or more whose [cosh] is this, for a value of 1 or more.
native fn acosh(x: num) -> num

## The x whose [tanh] is this, for a value between -1 and 1.
native fn atanh(x: num) -> num

## The gamma function, which is `factorial(x - 1)` at a whole x. Zero and the
## negative whole numbers stop the program.
native fn gamma(x: num) -> num

## The natural logarithm of the absolute value of [gamma], for an x whose
## gamma is too large for a number.
native fn lgamma(x: num) -> num

## The slope of [lgamma] at an x above 0.
native fn digamma(x: num) -> num

## The beta function of two values above 0.
native fn beta(a: num, b: num) -> num

## The error function.
native fn erf(x: num) -> num

## 1 less [erf], accurate where erf is close to 1.
native fn erfc(x: num) -> num

## The x whose [erf] is this, for a value between -1 and 1.
native fn erfinv(x: num) -> num

## How many ways to choose k things from n, ignoring order. Exact up to 2^53.
native fn comb(n: num, k: num) -> num

## The product of the whole numbers from 1 to n. Above 170 the answer is too
## large for a number, and [lgamma] holds its logarithm.
native fn factorial(n: num) -> num

## The ratio of a circle's circumference to its diameter.
let pi = 3.141592653589793

## A full turn in radians, which is 2 * pi.
let tau = 6.283185307179586

## The base of the natural logarithm.
let e = 2.718281828459045

## More than any number, for a range with no end or a least value so far.
let inf = 1e999

## The cube root, defined for a negative x as well, since a real cube has
## a real root.
fn cbrt(x: num) -> num {
  if x < 0 {
    return -pow(-x, 1 / 3)
  }
  return pow(x, 1 / 3)
}

## The base 2 logarithm.
fn log2(x: num) -> num {
  return log(x) / log(2)
}

## The base 10 logarithm.
fn log10(x: num) -> num {
  return log(x) / log(10)
}

## The tangent of an angle in radians.
fn tan(x: num) -> num {
  return sin(x) / cos(x)
}

## The distance from the origin to (x, y).
fn hypot(x: num, y: num) -> num {
  return sqrt(x * x + y * y)
}

## Radians from degrees.
fn radians(degrees: num) -> num {
  return degrees * pi / 180
}

## Degrees from radians.
fn degrees(radians: num) -> num {
  return radians * 180 / pi
}

## The smallest whole number that is not below x.
fn ceil(x: num) -> num {
  let down = floor(x)
  if down == x {
    return down
  }
  return down + 1
}

test "roots and powers agree" {
  assert pow(2, 10) == 1024
  assert sqrt(2) * sqrt(2) near 2
  assert cbrt(-8) == -2
  assert pow(cbrt(27), 3) near 27
}

test "the trigonometry closes the circle" {
  assert sin(pi / 2) near 1
  assert cos(pi) near -1
  assert tan(pi / 4) near 1
  assert atan2(1, 1) near pi / 4
  assert degrees(radians(90)) near 90
  assert hypot(3, 4) near 5
}

test "the hyperbolic functions match their tables" {
  # Python's math module.
  assert sinh(1.5) near 2.1292794550948173 within 1e-14
  assert cosh(1.5) near 2.352409615243247 within 1e-14
  assert tanh(0.5) near 0.46211715726000974 within 1e-15
  assert asinh(-2) near -1.4436354751788103 within 1e-14
  assert acosh(3) near 1.762747174039086 within 1e-14
  assert atanh(0.5) near 0.5493061443340549 within 1e-15
  assert asinh(1e-9) near 1e-9 within 1e-24
  assert fails {
    acosh(0.5)
  }
  assert fails {
    atanh(1)
  }
}

test "inf is beyond every number" {
  assert inf > 1e308
  assert -inf < -1e308
  assert inf == inf + 1
}

test "a log undoes an exp" {
  assert log(exp(3)) near 3
  assert log2(1024) near 10
  assert log10(1000) near 3
}

test "ceil rounds up and leaves a whole number alone" {
  assert ceil(2.1) == 3
  assert ceil(-2.1) == -2
  assert ceil(4) == 4
}

test "a negative square root is refused" {
  assert fails {
    sqrt(-1)
  }
}

test "gamma extends the factorial" {
  assert factorial(0) == 1
  assert factorial(10) == 3628800
  assert gamma(11) near factorial(10)
  assert gamma(0.5) near sqrt(pi)
  assert lgamma(101) near log(factorial(100))
  assert beta(2, 3) near 1 / 12
}

test "erfinv undoes erf" {
  assert erf(erfinv(0.5)) near 0.5
  assert erf(1) + erfc(1) near 1
}

test "comb counts hands of cards" {
  assert comb(52, 5) == 2598960
  assert comb(3, 5) == 0
}

test "a value with no answer is refused" for bad in [
  fn() => log(0),
  fn() => gamma(0),
  fn() => erfinv(1),
  fn() => comb(2.5, 1),
  fn() => factorial(171),
  fn() => exp(1000),
] {
  assert fails {
    bad()
  }
}
