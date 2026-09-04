# The arithmetic the operators do not cover: powers, roots, logs and
# trigonometry. Angles are in radians, as everywhere else.
#
#     use "math"
#     math.pow(2, 10)
#     math.sqrt(2)
#
# The native half is only what bottoms out in the C library: pow, sqrt,
# exp, log and the circular functions. Everything else is written from
# those.

## x raised to the power y. A negative x with a fractional y has no real
## answer and stops the program.
native fn pow(x: num, y: num) -> num

## The square root. A negative x stops the program.
native fn sqrt(x: num) -> num

## e raised to x.
native fn exp(x: num) -> num

## The natural logarithm. Zero and below stop the program.
native fn log(x: num) -> num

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

## The ratio of a circle's circumference to its diameter.
let pi = 3.141592653589793

## A full turn in radians, which is 2 * pi.
let tau = 6.283185307179586

## The base of the natural logarithm.
let e = 2.718281828459045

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
