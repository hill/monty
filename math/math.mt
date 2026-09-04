# The arithmetic the operators do not cover: powers, roots, logs and
# trigonometry. Angles are in radians, as everywhere else.
#
#     use "math"
#     math.pow(2, 10)
#     math.sqrt(2)

## x raised to the power y. A negative x with a fractional y has no real
## answer and stops the program.
native fn pow(x: num, y: num) -> num

## The square root. A negative x stops the program.
native fn sqrt(x: num) -> num

## The cube root, defined for a negative x as well, since a real cube has
## a real root.
native fn cbrt(x: num) -> num

## e raised to x.
native fn exp(x: num) -> num

## The natural logarithm. Zero and below stop the program.
native fn log(x: num) -> num

## The base 2 logarithm.
native fn log2(x: num) -> num

## The base 10 logarithm.
native fn log10(x: num) -> num

## The sine of an angle in radians.
native fn sin(x: num) -> num

## The cosine of an angle in radians.
native fn cos(x: num) -> num

## The tangent of an angle in radians.
native fn tan(x: num) -> num

## The angle whose sine is x, from -pi/2 to pi/2.
native fn asin(x: num) -> num

## The angle whose cosine is x, from 0 to pi.
native fn acos(x: num) -> num

## The angle whose tangent is x, from -pi/2 to pi/2.
native fn atan(x: num) -> num

## The angle of the point (x, y) from the positive x axis, from -pi to pi.
## Two arguments rather than a ratio, so the quadrant is known.
native fn atan2(y: num, x: num) -> num

## The distance from the origin to (x, y).
native fn hypot(x: num, y: num) -> num

## Radians from degrees.
native fn radians(degrees: num) -> num

## Degrees from radians.
native fn degrees(radians: num) -> num

## The smallest whole number that is not below x.
native fn ceil(x: num) -> num

## The ratio of a circle's circumference to its diameter.
let pi = 3.141592653589793

## A full turn in radians, which is 2 * pi.
let tau = 6.283185307179586

## The base of the natural logarithm.
let e = 2.718281828459045

test "roots and powers agree" {
  assert pow(2, 10) == 1024
  assert sqrt(2) * sqrt(2) near 2
  assert cbrt(-8) == -2
  assert pow(cbrt(27), 3) near 27
}

test "the trigonometry closes the circle" {
  assert sin(pi / 2) near 1
  assert cos(pi) near -1
  assert atan2(1, 1) near pi / 4
  assert degrees(radians(90)) near 90
}

test "a log undoes an exp" {
  assert log(exp(3)) near 3
  assert log2(1024) near 10
  assert log10(1000) near 3
}

test "a negative square root is refused" {
  assert fails {
    sqrt(-1)
  }
}
