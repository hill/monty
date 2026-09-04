import math as _math

from monty.errors import MontyError


def pow(x, y):
    try:
        return float(_math.pow(x, y))
    except (ValueError, OverflowError) as error:
        raise MontyError(f"pow({x}, {y}) has no real answer: {error}") from None


def sqrt(x):
    if x < 0:
        raise MontyError(f"sqrt({x}) has no real answer")
    return _math.sqrt(x)


def cbrt(x):
    return _math.copysign(abs(x) ** (1 / 3), x)


def exp(x):
    return _math.exp(x)


def log(x):
    if x <= 0:
        raise MontyError(f"log({x}) is undefined")
    return _math.log(x)


def log2(x):
    if x <= 0:
        raise MontyError(f"log2({x}) is undefined")
    return _math.log2(x)


def log10(x):
    if x <= 0:
        raise MontyError(f"log10({x}) is undefined")
    return _math.log10(x)


def sin(x):
    return _math.sin(x)


def cos(x):
    return _math.cos(x)


def tan(x):
    return _math.tan(x)


def asin(x):
    if not -1 <= x <= 1:
        raise MontyError(f"asin({x}) wants a value from -1 to 1")
    return _math.asin(x)


def acos(x):
    if not -1 <= x <= 1:
        raise MontyError(f"acos({x}) wants a value from -1 to 1")
    return _math.acos(x)


def atan(x):
    return _math.atan(x)


def atan2(y, x):
    return _math.atan2(y, x)


def hypot(x, y):
    return _math.hypot(x, y)


def radians(degrees):
    return _math.radians(degrees)


def degrees(radians):
    return _math.degrees(radians)


def ceil(x):
    return float(_math.ceil(x))
