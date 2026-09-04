"""Colour spaces, as arithmetic on a Colour.

A Colour is four encoded sRGB channels. Every space here is reached by
undoing the transfer function first, so all of the maths runs on linear
light, and comes back through the one door that knows the display's
gamut. A conversion that lands outside that gamut stops the program
rather than clipping in silence; `clip` and `fit` are the two spellings
of "the nearest colour the display can show", and a program that wants
one says which.
"""

import math

from monty.errors import MontyError
from monty.media import Colour

# Half a code value. A round trip through cube roots and back lands a
# hair outside 0 to 1, and that is not out of gamut.
SLACK = 0.5 / 255


# ---- the transfer function ---------------------------------------------


def decode(v):
    """One encoded sRGB channel, 0 to 1, as linear light."""
    v = float(v)
    if v <= 0.04045:
        return v / 12.92
    return ((v + 0.055) / 1.055) ** 2.4


def encode(v):
    """Linear light, 0 to 1, as one encoded sRGB channel."""
    v = float(v)
    if v <= 0.0031308:
        return 12.92 * v
    return 1.055 * v ** (1 / 2.4) - 0.055


def linear(c):
    return {"r": decode(c.r / 255), "g": decode(c.g / 255), "b": decode(c.b / 255)}


def _channels(l):
    return float(l["r"]), float(l["g"]), float(l["b"])


def in_gamut(l):
    return all(-SLACK <= v <= 1 + SLACK for v in _channels(l))


def _encode_channel(v):
    return int(round(encode(min(max(v, 0.0), 1.0)) * 255))


def clip(l):
    r, g, b = _channels(l)
    return Colour(_encode_channel(r), _encode_channel(g), _encode_channel(b))


def _colour(l, what: str, hint: str):
    if not in_gamut(l):
        r, g, b = _channels(l)
        raise MontyError(
            f"{what} is outside the sRGB gamut, linear ({r:.3f}, {g:.3f}, {b:.3f})",
            hint=hint,
        )
    return clip(l)


def from_linear(l):
    return _colour(l, "this colour", "chroma.clip(l) takes the nearest the display can show")


# ---- CIE XYZ and chromaticity, D65 ---------------------------------------


def xyz_of_linear(l):
    r, g, b = _channels(l)
    return {
        "x": 0.4124564 * r + 0.3575761 * g + 0.1804375 * b,
        "y": 0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
        "z": 0.0193339 * r + 0.1191920 * g + 0.9503041 * b,
    }


def linear_of_xyz(t):
    x, y, z = float(t["x"]), float(t["y"]), float(t["z"])
    return {
        "r": 3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
        "g": -0.9692660 * x + 1.8760108 * y + 0.0415560 * z,
        "b": 0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    }


def xyz(c):
    return xyz_of_linear(linear(c))


def from_xyz(t):
    return _colour(linear_of_xyz(t), "this XYZ", "chroma.clip(chroma.linear_of_xyz(t)) for the nearest")


def chromaticity(t):
    x, y, z = float(t["x"]), float(t["y"]), float(t["z"])
    total = x + y + z
    if total == 0:
        return {"x": 0.3127, "y": 0.3290}
    return {"x": x / total, "y": y / total}


def xy(c):
    return chromaticity(xyz(c))


def xyz_of_xy(point, luminance):
    x, y = float(point["x"]), float(point["y"])
    if y <= 0:
        raise MontyError("a chromaticity with y = 0 has no luminance to scale")
    scale = float(luminance) / y
    return {"x": x * scale, "y": float(luminance), "z": (1 - x - y) * scale}


# The CIE 1931 2 degree standard observer at 5 nm steps, from the CVRL
# tables. A wavelength between two rows is read off the line between them.
CMF_TABLE = (
    (380, 0.001368, 0.000039, 0.006450),
    (385, 0.002236, 0.000064, 0.010550),
    (390, 0.004243, 0.000120, 0.020050),
    (395, 0.007650, 0.000217, 0.036210),
    (400, 0.014310, 0.000396, 0.067850),
    (405, 0.023190, 0.000640, 0.110200),
    (410, 0.043510, 0.001210, 0.207400),
    (415, 0.077630, 0.002180, 0.371300),
    (420, 0.134380, 0.004000, 0.645600),
    (425, 0.214770, 0.007300, 1.039050),
    (430, 0.283900, 0.011600, 1.385600),
    (435, 0.328500, 0.016840, 1.622960),
    (440, 0.348280, 0.023000, 1.747060),
    (445, 0.348060, 0.029800, 1.782600),
    (450, 0.336200, 0.038000, 1.772110),
    (455, 0.318700, 0.048000, 1.744100),
    (460, 0.290800, 0.060000, 1.669200),
    (465, 0.251100, 0.073900, 1.528100),
    (470, 0.195360, 0.090980, 1.287640),
    (475, 0.142100, 0.112600, 1.041900),
    (480, 0.095640, 0.139020, 0.812950),
    (485, 0.057950, 0.169300, 0.616200),
    (490, 0.032010, 0.208020, 0.465180),
    (495, 0.014700, 0.258600, 0.353300),
    (500, 0.004900, 0.323000, 0.272000),
    (505, 0.002400, 0.407300, 0.212300),
    (510, 0.009300, 0.503000, 0.158200),
    (515, 0.029100, 0.608200, 0.111700),
    (520, 0.063270, 0.710000, 0.078250),
    (525, 0.109600, 0.793200, 0.057250),
    (530, 0.165500, 0.862000, 0.042160),
    (535, 0.225750, 0.914850, 0.029840),
    (540, 0.290400, 0.954000, 0.020300),
    (545, 0.359700, 0.980300, 0.013400),
    (550, 0.433450, 0.994950, 0.008750),
    (555, 0.512050, 1.000000, 0.005750),
    (560, 0.594500, 0.995000, 0.003900),
    (565, 0.678400, 0.978600, 0.002750),
    (570, 0.762100, 0.952000, 0.002100),
    (575, 0.842500, 0.915400, 0.001800),
    (580, 0.916300, 0.870000, 0.001650),
    (585, 0.978600, 0.816300, 0.001400),
    (590, 1.026300, 0.757000, 0.001100),
    (595, 1.056700, 0.694900, 0.001000),
    (600, 1.062200, 0.631000, 0.000800),
    (605, 1.045600, 0.566800, 0.000600),
    (610, 1.002600, 0.503000, 0.000340),
    (615, 0.938400, 0.441200, 0.000240),
    (620, 0.854450, 0.381000, 0.000190),
    (625, 0.751400, 0.321000, 0.000100),
    (630, 0.642400, 0.265000, 0.000050),
    (635, 0.541900, 0.217000, 0.000030),
    (640, 0.447900, 0.175000, 0.000020),
    (645, 0.360800, 0.138200, 0.000010),
    (650, 0.283500, 0.107000, 0.000000),
    (655, 0.218700, 0.081600, 0.000000),
    (660, 0.164900, 0.061000, 0.000000),
    (665, 0.121200, 0.044580, 0.000000),
    (670, 0.087400, 0.032000, 0.000000),
    (675, 0.063600, 0.023200, 0.000000),
    (680, 0.046770, 0.017000, 0.000000),
    (685, 0.032900, 0.011920, 0.000000),
    (690, 0.022700, 0.008210, 0.000000),
    (695, 0.015840, 0.005723, 0.000000),
    (700, 0.011359, 0.004102, 0.000000),
    (705, 0.008111, 0.002929, 0.000000),
    (710, 0.005790, 0.002091, 0.000000),
    (715, 0.004109, 0.001484, 0.000000),
    (720, 0.002899, 0.001047, 0.000000),
    (725, 0.002049, 0.000740, 0.000000),
    (730, 0.001440, 0.000520, 0.000000),
    (735, 0.001000, 0.000361, 0.000000),
    (740, 0.000690, 0.000249, 0.000000),
    (745, 0.000476, 0.000172, 0.000000),
    (750, 0.000332, 0.000120, 0.000000),
    (755, 0.000235, 0.000085, 0.000000),
    (760, 0.000166, 0.000060, 0.000000),
    (765, 0.000117, 0.000042, 0.000000),
    (770, 0.000083, 0.000030, 0.000000),
    (775, 0.000059, 0.000021, 0.000000),
    (780, 0.000042, 0.000015, 0.000000),
)


def cmf(wavelength):
    """The CIE 1931 2 degree colour matching functions at one wavelength:
    how much of X, Y and Z a unit of that light adds. Zero outside 380 to
    780 nm, where the observer sees nothing."""
    w = float(wavelength)
    if w < 380 or w > 780:
        return {"x": 0.0, "y": 0.0, "z": 0.0}
    index = int((w - 380) // 5)
    low = CMF_TABLE[min(index, len(CMF_TABLE) - 1)]
    high = CMF_TABLE[min(index + 1, len(CMF_TABLE) - 1)]
    t = (w - low[0]) / 5 if high[0] != low[0] else 0.0
    return {
        "x": low[1] + (high[1] - low[1]) * t,
        "y": low[2] + (high[2] - low[2]) * t,
        "z": low[3] + (high[3] - low[3]) * t,
    }


def _locus():
    """The spectral locus as a polygon, closed by the line of purples.
    Past 700 nm the locus sits still on its red end, so it stops there."""
    points = []
    for nm in range(380, 701, 5):
        point = chromaticity(cmf(nm))
        points.append((point["x"], point["y"]))
    return points


LOCUS = _locus()


def visible(point):
    """Whether a chromaticity is a colour at all, which is whether it lies
    inside the spectral locus. Outside it no light has that chromaticity,
    so a diagram leaves it blank."""
    x, y = float(point["x"]), float(point["y"])
    inside = False
    n = len(LOCUS)
    for i in range(n):
        x1, y1 = LOCUS[i]
        x2, y2 = LOCUS[(i + 1) % n]
        if (y1 > y) != (y2 > y) and x < (x2 - x1) * (y - y1) / (y2 - y1) + x1:
            inside = not inside
    return inside


_OFFSETS = ((-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25))


def coverage(point, size):
    """How much of a box of this width around a chromaticity lies inside
    the locus, from four sub-samples. Blending a pixel's colour by this at
    the edge is what keeps a painted diagram from looking stepped."""
    x, y, s = float(point["x"]), float(point["y"]), float(size)
    inside = sum(visible({"x": x + dx * s, "y": y + dy * s}) for dx, dy in _OFFSETS)
    return inside / 4


def gamut_coverage(point, luminance, size):
    """How much of a box around a chromaticity the display can show at
    this luminance, from four sub-samples, for the same reason."""
    x, y, s = float(point["x"]), float(point["y"]), float(size)
    inside = 0
    for dx, dy in _OFFSETS:
        sample = {"x": x + dx * s, "y": y + dy * s}
        if sample["y"] <= 0:
            continue
        if in_gamut(linear_of_xyz(xyz_of_xy(sample, luminance))):
            inside += 1
    return inside / 4


def wavelength(nm):
    """The hue of one wavelength as the display shows it: the matching
    functions give a point outside the gamut for every spectral colour,
    so the negative channel is dropped and the rest scaled to full
    brightness. What survives is the hue, which is what a spectrum is for."""
    l = linear_of_xyz(cmf(nm))
    r, g, b = (max(v, 0.0) for v in _channels(l))
    peak = max(r, g, b)
    if peak == 0:
        return Colour(0, 0, 0)
    return clip({"r": r / peak, "g": g / peak, "b": b / peak})


# ---- CIELAB, D65 ----------------------------------------------------------

WHITE = (0.95047, 1.0, 1.08883)
_DELTA = 6 / 29


def _lab_f(t):
    if t > _DELTA**3:
        return t ** (1 / 3)
    return t / (3 * _DELTA**2) + 4 / 29


def _lab_f_inverse(t):
    if t > _DELTA:
        return t**3
    return 3 * _DELTA**2 * (t - 4 / 29)


def lab(c):
    t = xyz(c)
    fx, fy, fz = (_lab_f(v / w) for v, w in zip((t["x"], t["y"], t["z"]), WHITE))
    return {"l": 116 * fy - 16, "a": 500 * (fx - fy), "b": 200 * (fy - fz)}


def _linear_of_lab(v):
    fy = (float(v["l"]) + 16) / 116
    fx = float(v["a"]) / 500 + fy
    fz = fy - float(v["b"]) / 200
    x, y, z = (_lab_f_inverse(f) * w for f, w in zip((fx, fy, fz), WHITE))
    return linear_of_xyz({"x": x, "y": y, "z": z})


def from_lab(v):
    return _colour(_linear_of_lab(v), "this Lab colour", "a lower a and b, or chroma.clip")


# ---- OKLab and OKLCH, Bjorn Ottosson 2020 --------------------------------


def _lms_of_linear(l):
    r, g, b = _channels(l)
    return (
        0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b,
        0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b,
        0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b,
    )


def _cbrt(v):
    return math.copysign(abs(v) ** (1 / 3), v)


def _oklab_of_linear(l):
    lm, m, s = (_cbrt(v) for v in _lms_of_linear(l))
    return {
        "l": 0.2104542553 * lm + 0.7936177850 * m - 0.0040720468 * s,
        "a": 1.9779984951 * lm - 2.4285922050 * m + 0.4505937099 * s,
        "b": 0.0259040371 * lm + 0.7827717662 * m - 0.8086757660 * s,
    }


def _linear_of_oklab(v):
    L, a, b = float(v["l"]), float(v["a"]), float(v["b"])
    lm = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3
    m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3
    s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3
    return {
        "r": 4.0767416621 * lm - 3.3077115913 * m + 0.2309699292 * s,
        "g": -1.2684380046 * lm + 2.6097574011 * m - 0.3413193965 * s,
        "b": -0.0041960863 * lm - 0.7034186147 * m + 1.7076147010 * s,
    }


def lms(c):
    lm, m, s = _lms_of_linear(linear(c))
    return {"l": lm, "m": m, "s": s}


def oklab(c):
    return _oklab_of_linear(linear(c))


def from_oklab(v):
    return _colour(_linear_of_oklab(v), "this OKLab colour", "chroma.fit(chroma.lch_of(v)) keeps the hue and lowers the chroma")


def lch_of(v):
    a, b = float(v["a"]), float(v["b"])
    hue = math.degrees(math.atan2(b, a)) % 360
    return {"l": float(v["l"]), "c": math.hypot(a, b), "h": hue}


def lab_of(v):
    h = math.radians(float(v["h"]))
    return {"l": float(v["l"]), "a": float(v["c"]) * math.cos(h), "b": float(v["c"]) * math.sin(h)}


def oklch(c):
    return lch_of(oklab(c))


def from_oklch(v):
    return _colour(_linear_of_oklab(lab_of(v)), "this OKLCH colour", "chroma.fit(v) keeps the hue and lowers the chroma")


def fit(v):
    """The colour with this lightness and hue and the most chroma the
    display can show, found by halving the chroma until it fits. Black
    and white have no chroma to keep, so a lightness past either end
    lands on it."""
    L = min(max(float(v["l"]), 0.0), 1.0)
    h = float(v["h"])
    low, high = 0.0, max(float(v["c"]), 0.0)
    if in_gamut(_linear_of_oklab(lab_of({"l": L, "c": high, "h": h}))):
        return clip(_linear_of_oklab(lab_of({"l": L, "c": high, "h": h})))
    for _ in range(24):
        mid = (low + high) / 2
        if in_gamut(_linear_of_oklab(lab_of({"l": L, "c": mid, "h": h}))):
            low = mid
        else:
            high = mid
    return clip(_linear_of_oklab(lab_of({"l": L, "c": low, "h": h})))


# ---- HSL, the foil --------------------------------------------------------


def hsl(c):
    r, g, b = c.r / 255, c.g / 255, c.b / 255
    top, bottom = max(r, g, b), min(r, g, b)
    l = (top + bottom) / 2
    if top == bottom:
        return {"h": 0.0, "s": 0.0, "l": l}
    d = top - bottom
    s = d / (2 - top - bottom) if l > 0.5 else d / (top + bottom)
    if top == r:
        h = (g - b) / d + (6 if g < b else 0)
    elif top == g:
        h = (b - r) / d + 2
    else:
        h = (r - g) / d + 4
    return {"h": h * 60 % 360, "s": s, "l": l}


def _hue_channel(p, q, t):
    t %= 1
    if t < 1 / 6:
        return p + (q - p) * 6 * t
    if t < 1 / 2:
        return q
    if t < 2 / 3:
        return p + (q - p) * (2 / 3 - t) * 6
    return p


def from_hsl(v):
    h, s, l = float(v["h"]) / 360, float(v["s"]), float(v["l"])
    if s == 0:
        r = g = b = l
    else:
        q = l * (1 + s) if l < 0.5 else l + s - l * s
        p = 2 * l - q
        r, g, b = (_hue_channel(p, q, h + shift) for shift in (1 / 3, 0, -1 / 3))
    return Colour(*(int(round(min(max(v, 0.0), 1.0) * 255)) for v in (r, g, b)))


# ---- what a colour is like -----------------------------------------------


def lightness(c):
    return oklab(c)["l"]


def luminance(c):
    return xyz(c)["y"]


def contrast(a, b):
    """WCAG 2 contrast, from 1 to 21. The 0.05 stands for the light a
    screen reflects, which is why black on white is not infinite."""
    ya, yb = luminance(a), luminance(b)
    light, dark = max(ya, yb), min(ya, yb)
    return (light + 0.05) / (dark + 0.05)


def distance(a, b):
    """Euclidean distance in OKLab, where a step of about 0.02 is the
    smallest difference most people notice."""
    p, q = oklab(a), oklab(b)
    return math.sqrt((p["l"] - q["l"]) ** 2 + (p["a"] - q["a"]) ** 2 + (p["b"] - q["b"]) ** 2)


def grey(c):
    return clip(_linear_of_oklab({"l": lightness(c), "a": 0.0, "b": 0.0}))


def saturate(c, factor):
    v = oklch(c)
    return fit({"l": v["l"], "c": v["c"] * float(factor), "h": v["h"]})


def lighten(c, amount):
    v = oklch(c)
    return fit({"l": v["l"] + float(amount), "c": v["c"], "h": v["h"]})


def rotate(c, degrees):
    v = oklch(c)
    return fit({"l": v["l"], "c": v["c"], "h": (v["h"] + float(degrees)) % 360})


# ---- mixing ---------------------------------------------------------------


def _lerp(p, q, t):
    return p + (q - p) * t


def _lerp_hue(p, q, t, achromatic_p, achromatic_q):
    """Around the shorter arc, and a grey has no hue of its own so it
    takes the other end's rather than dragging the blend through red."""
    if achromatic_p:
        return q
    if achromatic_q:
        return p
    delta = ((q - p + 180) % 360) - 180
    return (p + delta * t) % 360


def _to_space(c, space):
    if space == "srgb":
        return {"r": c.r / 255, "g": c.g / 255, "b": c.b / 255}
    if space == "linear":
        return linear(c)
    if space == "oklab":
        return oklab(c)
    if space == "oklch":
        return oklch(c)
    if space == "lab":
        return lab(c)
    if space == "hsl":
        return hsl(c)
    raise MontyError(f"no colour space named {space!r}")


def _from_space(v, space):
    if space == "srgb":
        return Colour(*(int(round(min(max(v[k], 0.0), 1.0) * 255)) for k in "rgb"))
    if space == "linear":
        return clip(v)
    if space == "oklab":
        return clip(_linear_of_oklab(v))
    if space == "oklch":
        return clip(_linear_of_oklab(lab_of(v)))
    if space == "lab":
        return clip(_linear_of_lab(v))
    return from_hsl(v)


def mix(a, b, t, space="oklab"):
    """The colour t of the way from a to b, blended in the named space
    and clipped to the gamut, since a straight line between two colours
    the display can show may leave it in a perceptual space."""
    t = float(t)
    p, q = _to_space(a, space), _to_space(b, space)
    out = {}
    for key in p:
        if key == "h":
            out[key] = _lerp_hue(p[key], q[key], t, p.get("c", p.get("s", 1)) < 1e-6, q.get("c", q.get("s", 1)) < 1e-6)
        else:
            out[key] = _lerp(p[key], q[key], t)
    return _from_space(out, space)


def ramp(a, b, count, space="oklab"):
    n = int(count)
    if n < 2:
        raise MontyError("ramp wants at least two colours")
    return [mix(a, b, i / (n - 1), space) for i in range(n)]


def hues(l, c, count):
    """count colours around the OKLCH hue circle at one lightness and one
    chroma, each fitted to the gamut, so the sweep is as even as the
    display allows."""
    n = int(count)
    if n < 1:
        raise MontyError("hues wants at least one colour")
    return [fit({"l": float(l), "c": float(c), "h": 360 * i / n}) for i in range(n)]
