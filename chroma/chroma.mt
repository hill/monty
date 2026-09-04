# Colour spaces, as arithmetic on a Colour.
#
# A Colour is four encoded sRGB channels, which is how a display takes a
# colour and how a person writes one down. Every other space here is a
# different set of numbers for the same light: linear for arithmetic on
# light, XYZ and xy for what the eye measures, OKLab and OKLCH for what a
# person sees, CIELAB and HSL for comparison. Each is a record, so it
# destructures and prints like any other.
#
#     use "chroma"
#     chroma.oklch(colour("#9b51e0"))
#     chroma.mix(colour("#fff"), colour("#00f"), 0.5, "oklab")
#
# Nothing here calls a model, and nothing here is native: every space is
# reached by undoing the transfer function, so all of the maths runs on
# linear light and comes back through the one door that knows the
# display's gamut. A conversion that leaves the gamut stops the program,
# and `clip` and `fit` are the two ways to ask for the nearest colour it
# can show.

use "math"

## Linear light, the encoded channels with the transfer function undone.
## 0 to 1 for a colour the display can show, and anything at all for one
## it cannot.
type Linear = {r: num, g: num, b: num}

## CIE 1931 XYZ, the eye's three responses, with y the luminance and the
## D65 white at y = 1.
type Xyz = {x: num, y: num, z: num}

## A chromaticity, the hue and saturation of an XYZ colour with the
## brightness divided out.
type Xy = {x: num, y: num}

## The long, medium and short cone responses OKLab starts from.
type Lms = {l: num, m: num, s: num}

## OKLab. l is perceived lightness from 0 to 1, a runs green to red and b
## blue to yellow, both about -0.4 to 0.4 for the sRGB gamut.
type Oklab = {l: num, a: num, b: num}

## OKLab in polar form: lightness, chroma and a hue in degrees.
type Oklch = {l: num, c: num, h: num}

## CIELAB, the 1976 space. l runs 0 to 100.
type Lab = {l: num, a: num, b: num}

## HSL, a hue in degrees with saturation and lightness from 0 to 1. Not
## perceptual, and here so the difference can be seen.
type Hsl = {h: num, s: num, l: num}

## The spaces a blend can run in.
type Space = str in ["srgb", "linear", "oklab", "oklch", "lab", "hsl"]

## The stretch of one horizontal line of the chromaticity diagram, from
## the lowest x to the highest, that some condition holds on.
type Span = {low: num, high: num}

# ---- the transfer function ------------------------------------------

## One encoded sRGB channel, 0 to 1, as linear light.
##
##     decode(0.5)  #=> 0.214041
fn decode(v: num) -> num {
  if v <= 0.04045 {
    return v / 12.92
  }
  return math.pow((v + 0.055) / 1.055, 2.4)
}

## Linear light, 0 to 1, as one encoded sRGB channel.
fn encode(v: num) -> num {
  if v <= 0.0031308 {
    return 12.92 * v
  }
  return 1.055 * math.pow(v, 1 / 2.4) - 0.055
}

## A colour as linear light.
fn linear(c: Colour) -> Linear {
  return {r: decode(c.r / 255), g: decode(c.g / 255), b: decode(c.b / 255)}
}

# Half a code value. A round trip through cube roots and back lands a
# hair outside 0 to 1, and that is not out of gamut.
let _slack = 0.5 / 255

fn _within(v: num) -> bool {
  return v >= -_slack and v <= 1 + _slack
}

## Whether the display can show this linear light.
fn in_gamut(l: Linear) -> bool {
  return _within(l.r) and _within(l.g) and _within(l.b)
}

fn _channel(v: num) -> num {
  return round(encode(min(max(v, 0), 1)) * 255)
}

## The nearest colour the display can show, each channel clamped to the
## gamut on its own. Cheap, and it can shift the hue; [fit] keeps it.
fn clip(l: Linear) -> Colour {
  return rgb(_channel(l.r), _channel(l.g), _channel(l.b))
}

fn _colour(l: Linear, what: str, hint: str) -> Colour {
  if not in_gamut(l) {
    fail("${what} is outside the sRGB gamut, linear (${round(l.r, 3)}, ${round(l.g, 3)}, ${round(l.b, 3)}); ${hint}")
  }
  return clip(l)
}

## The colour of some linear light, which stops the program when the light
## is outside the sRGB gamut.
fn from_linear(l: Linear) -> Colour {
  return _colour(l, "this colour", "chroma.clip(l) takes the nearest the display can show")
}

# ---- CIE XYZ and chromaticity, D65 -----------------------------------

fn _xyz_of_linear(l: Linear) -> Xyz {
  return {
    x: 0.4124564 * l.r + 0.3575761 * l.g + 0.1804375 * l.b,
    y: 0.2126729 * l.r + 0.7151522 * l.g + 0.0721750 * l.b,
    z: 0.0193339 * l.r + 0.1191920 * l.g + 0.9503041 * l.b,
  }
}

# The rows of the matrix from XYZ back to linear sRGB, one per channel.
let _xyz_rows = [
  [3.2404542, -1.5371385, -0.4985314],
  [-0.9692660, 1.8760108, 0.0415560],
  [0.0556434, -0.2040259, 1.0572252],
]

## The linear light of an XYZ point, whatever the gamut says.
fn linear_of_xyz(t: Xyz) -> Linear {
  return {
    r: 3.2404542 * t.x - 1.5371385 * t.y - 0.4985314 * t.z,
    g: -0.9692660 * t.x + 1.8760108 * t.y + 0.0415560 * t.z,
    b: 0.0556434 * t.x - 0.2040259 * t.y + 1.0572252 * t.z,
  }
}

## A colour in CIE XYZ.
fn xyz(c: Colour) -> Xyz {
  return _xyz_of_linear(linear(c))
}

## The colour of an XYZ point, which stops the program outside the gamut.
fn from_xyz(t: Xyz) -> Colour {
  return _colour(linear_of_xyz(t), "this XYZ", "chroma.clip(chroma.linear_of_xyz(t)) for the nearest")
}

## The chromaticity of an XYZ point. No light at all has no chromaticity,
## so black sits at the white point.
fn chromaticity(t: Xyz) -> Xy {
  let total = t.x + t.y + t.z
  if total == 0 {
    return {x: 0.3127, y: 0.3290}
  }
  return {x: t.x / total, y: t.y / total}
}

## A colour's chromaticity.
fn xy(c: Colour) -> Xy {
  return chromaticity(xyz(c))
}

## The XYZ point with this chromaticity and luminance.
fn xyz_of_xy(point: Xy, luminance: num) -> Xyz {
  if point.y <= 0 {
    fail("a chromaticity with y = 0 has no luminance to scale")
  }
  let scale = luminance / point.y
  return {x: point.x * scale, y: luminance, z: (1 - point.x - point.y) * scale}
}

# The CIE 1931 2 degree standard observer at 5 nm steps, from the CVRL
# tables: wavelength, then x, y and z. A wavelength between two rows is
# read off the line between them.
let _cmf_table = [
  [380, 0.001368, 0.000039, 0.006450],
  [385, 0.002236, 0.000064, 0.010550],
  [390, 0.004243, 0.000120, 0.020050],
  [395, 0.007650, 0.000217, 0.036210],
  [400, 0.014310, 0.000396, 0.067850],
  [405, 0.023190, 0.000640, 0.110200],
  [410, 0.043510, 0.001210, 0.207400],
  [415, 0.077630, 0.002180, 0.371300],
  [420, 0.134380, 0.004000, 0.645600],
  [425, 0.214770, 0.007300, 1.039050],
  [430, 0.283900, 0.011600, 1.385600],
  [435, 0.328500, 0.016840, 1.622960],
  [440, 0.348280, 0.023000, 1.747060],
  [445, 0.348060, 0.029800, 1.782600],
  [450, 0.336200, 0.038000, 1.772110],
  [455, 0.318700, 0.048000, 1.744100],
  [460, 0.290800, 0.060000, 1.669200],
  [465, 0.251100, 0.073900, 1.528100],
  [470, 0.195360, 0.090980, 1.287640],
  [475, 0.142100, 0.112600, 1.041900],
  [480, 0.095640, 0.139020, 0.812950],
  [485, 0.057950, 0.169300, 0.616200],
  [490, 0.032010, 0.208020, 0.465180],
  [495, 0.014700, 0.258600, 0.353300],
  [500, 0.004900, 0.323000, 0.272000],
  [505, 0.002400, 0.407300, 0.212300],
  [510, 0.009300, 0.503000, 0.158200],
  [515, 0.029100, 0.608200, 0.111700],
  [520, 0.063270, 0.710000, 0.078250],
  [525, 0.109600, 0.793200, 0.057250],
  [530, 0.165500, 0.862000, 0.042160],
  [535, 0.225750, 0.914850, 0.029840],
  [540, 0.290400, 0.954000, 0.020300],
  [545, 0.359700, 0.980300, 0.013400],
  [550, 0.433450, 0.994950, 0.008750],
  [555, 0.512050, 1.000000, 0.005750],
  [560, 0.594500, 0.995000, 0.003900],
  [565, 0.678400, 0.978600, 0.002750],
  [570, 0.762100, 0.952000, 0.002100],
  [575, 0.842500, 0.915400, 0.001800],
  [580, 0.916300, 0.870000, 0.001650],
  [585, 0.978600, 0.816300, 0.001400],
  [590, 1.026300, 0.757000, 0.001100],
  [595, 1.056700, 0.694900, 0.001000],
  [600, 1.062200, 0.631000, 0.000800],
  [605, 1.045600, 0.566800, 0.000600],
  [610, 1.002600, 0.503000, 0.000340],
  [615, 0.938400, 0.441200, 0.000240],
  [620, 0.854450, 0.381000, 0.000190],
  [625, 0.751400, 0.321000, 0.000100],
  [630, 0.642400, 0.265000, 0.000050],
  [635, 0.541900, 0.217000, 0.000030],
  [640, 0.447900, 0.175000, 0.000020],
  [645, 0.360800, 0.138200, 0.000010],
  [650, 0.283500, 0.107000, 0.000000],
  [655, 0.218700, 0.081600, 0.000000],
  [660, 0.164900, 0.061000, 0.000000],
  [665, 0.121200, 0.044580, 0.000000],
  [670, 0.087400, 0.032000, 0.000000],
  [675, 0.063600, 0.023200, 0.000000],
  [680, 0.046770, 0.017000, 0.000000],
  [685, 0.032900, 0.011920, 0.000000],
  [690, 0.022700, 0.008210, 0.000000],
  [695, 0.015840, 0.005723, 0.000000],
  [700, 0.011359, 0.004102, 0.000000],
  [705, 0.008111, 0.002929, 0.000000],
  [710, 0.005790, 0.002091, 0.000000],
  [715, 0.004109, 0.001484, 0.000000],
  [720, 0.002899, 0.001047, 0.000000],
  [725, 0.002049, 0.000740, 0.000000],
  [730, 0.001440, 0.000520, 0.000000],
  [735, 0.001000, 0.000361, 0.000000],
  [740, 0.000690, 0.000249, 0.000000],
  [745, 0.000476, 0.000172, 0.000000],
  [750, 0.000332, 0.000120, 0.000000],
  [755, 0.000235, 0.000085, 0.000000],
  [760, 0.000166, 0.000060, 0.000000],
  [765, 0.000117, 0.000042, 0.000000],
  [770, 0.000083, 0.000030, 0.000000],
  [775, 0.000059, 0.000021, 0.000000],
  [780, 0.000042, 0.000015, 0.000000],
]

## The CIE 1931 colour matching functions at one wavelength in nanometres:
## how much of X, Y and Z a unit of that light adds, from the standard
## observer's table. Zero outside 380 to 780 nm, where the observer sees
## nothing. Plotting the chromaticity of each visible wavelength draws the
## spectral locus.
fn cmf(wavelength: num) -> Xyz {
  if wavelength < 380 or wavelength > 780 {
    return {x: 0, y: 0, z: 0}
  }
  let last = len(_cmf_table) - 1
  let index = min(floor((wavelength - 380) / 5), last)
  let low = _cmf_table[index]
  let high = _cmf_table[min(index + 1, last)]
  let t = (wavelength - low[0]) / 5
  return {
    x: low[1] + (high[1] - low[1]) * t,
    y: low[2] + (high[2] - low[2]) * t,
    z: low[3] + (high[3] - low[3]) * t,
  }
}

# The spectral locus as a polygon, closed by the line of purples. Past
# 700 nm the locus sits still on its red end, so it stops there.
let _locus = range(380, 705, 5).map(fn(nm: num) => chromaticity(cmf(nm)))

## The visible stretch of one horizontal line of the chromaticity diagram,
## or missing when the line passes above or below the locus. The locus is
## convex, so one line crosses it twice at most, and a diagram paints a
## row from this rather than asking [visible] about every pixel.
fn visible_span(y: num) -> Span? {
  let low = 1
  let high = -1
  let n = len(_locus)
  for i in range(0, n) {
    let p = _locus[i]
    let q = _locus[(i + 1) % n]
    if (p.y > y) != (q.y > y) {
      let x = p.x + (q.x - p.x) * (y - p.y) / (q.y - p.y)
      low = min(low, x)
      high = max(high, x)
    }
  }
  if low > high {
    return missing
  }
  return {low: low, high: high}
}

## Whether a chromaticity is a colour at all: inside the spectral locus,
## closed by the line of purples, some light has it, and outside none
## does.
fn visible(point: Xy) -> bool {
  return match visible_span(point.y) {
    missing => false
    span => point.x >= span.low and point.x <= span.high
  }
}

## The stretch of one horizontal line of the diagram the display can show
## at a luminance, or missing when it can show none of it. Each channel
## is linear in x along the line, so the stretch is where all three stay
## between 0 and 1.
fn gamut_span(y: num, luminance: num) -> Span? {
  if y <= 0 or luminance <= 0 {
    return missing
  }
  let scale = luminance / y
  let low = -1
  let high = 2
  for row in _xyz_rows {
    # channel = (slope * x + offset) * scale, from xyz_of_xy written out.
    let slope = row[0] - row[2]
    let offset = row[1] * y + row[2] * (1 - y)
    let least = -_slack / scale - offset
    let most = (1 + _slack) / scale - offset
    if slope > 0 {
      low = max(low, least / slope)
      high = min(high, most / slope)
    } else if slope < 0 {
      low = max(low, most / slope)
      high = min(high, least / slope)
    } else if offset < least or offset > most {
      return missing
    }
  }
  if low > high {
    return missing
  }
  return {low: low, high: high}
}

## The hue of one wavelength as the display shows it, at full brightness.
## The matching functions put every spectral colour outside the gamut, so
## the negative channel is dropped and the rest scaled to full brightness.
## What survives is the hue, which is what a spectrum is for.
fn wavelength(nm: num) -> Colour {
  let l = linear_of_xyz(cmf(nm))
  let r = max(l.r, 0)
  let g = max(l.g, 0)
  let b = max(l.b, 0)
  let peak = max(r, g, b)
  if peak == 0 {
    return rgb(0, 0, 0)
  }
  return clip({r: r / peak, g: g / peak, b: b / peak})
}

# ---- CIELAB, D65 -------------------------------------------------------

let _white = {x: 0.95047, y: 1.0, z: 1.08883}
let _delta = 6 / 29

fn _lab_f(t: num) -> num {
  if t > _delta * _delta * _delta {
    return math.cbrt(t)
  }
  return t / (3 * _delta * _delta) + 4 / 29
}

fn _lab_f_inverse(t: num) -> num {
  if t > _delta {
    return t * t * t
  }
  return 3 * _delta * _delta * (t - 4 / 29)
}

## A colour in CIELAB.
fn lab(c: Colour) -> Lab {
  let t = xyz(c)
  let fx = _lab_f(t.x / _white.x)
  let fy = _lab_f(t.y / _white.y)
  let fz = _lab_f(t.z / _white.z)
  return {l: 116 * fy - 16, a: 500 * (fx - fy), b: 200 * (fy - fz)}
}

fn _linear_of_lab(v: Lab) -> Linear {
  let fy = (v.l + 16) / 116
  let fx = v.a / 500 + fy
  let fz = fy - v.b / 200
  return linear_of_xyz({
    x: _lab_f_inverse(fx) * _white.x,
    y: _lab_f_inverse(fy) * _white.y,
    z: _lab_f_inverse(fz) * _white.z,
  })
}

## The colour of a CIELAB point, which stops the program outside the gamut.
fn from_lab(v: Lab) -> Colour {
  return _colour(_linear_of_lab(v), "this Lab colour", "a lower a and b, or chroma.clip")
}

# ---- OKLab and OKLCH, Bjorn Ottosson 2020 ------------------------------

fn _lms_of_linear(l: Linear) -> Lms {
  return {
    l: 0.4122214708 * l.r + 0.5363325363 * l.g + 0.0514459929 * l.b,
    m: 0.2119034982 * l.r + 0.6806995451 * l.g + 0.1073969566 * l.b,
    s: 0.0883024619 * l.r + 0.2817188376 * l.g + 0.6299787005 * l.b,
  }
}

fn _oklab_of_linear(l: Linear) -> Oklab {
  let cone = _lms_of_linear(l)
  let lm = math.cbrt(cone.l)
  let m = math.cbrt(cone.m)
  let s = math.cbrt(cone.s)
  return {
    l: 0.2104542553 * lm + 0.7936177850 * m - 0.0040720468 * s,
    a: 1.9779984951 * lm - 2.4285922050 * m + 0.4505937099 * s,
    b: 0.0259040371 * lm + 0.7827717662 * m - 0.8086757660 * s,
  }
}

fn _cube(v: num) -> num {
  return v * v * v
}

fn _linear_of_oklab(v: Oklab) -> Linear {
  let lm = _cube(v.l + 0.3963377774 * v.a + 0.2158037573 * v.b)
  let m = _cube(v.l - 0.1055613458 * v.a - 0.0638541728 * v.b)
  let s = _cube(v.l - 0.0894841775 * v.a - 1.2914855480 * v.b)
  return {
    r: 4.0767416621 * lm - 3.3077115913 * m + 0.2309699292 * s,
    g: -1.2684380046 * lm + 2.6097574011 * m - 0.3413193965 * s,
    b: -0.0041960863 * lm - 0.7034186147 * m + 1.7076147010 * s,
  }
}

## The cone responses OKLab starts from.
fn lms(c: Colour) -> Lms {
  return _lms_of_linear(linear(c))
}

## A colour in OKLab.
fn oklab(c: Colour) -> Oklab {
  return _oklab_of_linear(linear(c))
}

## The colour of an OKLab point, which stops the program outside the gamut.
fn from_oklab(v: Oklab) -> Colour {
  return _colour(_linear_of_oklab(v), "this OKLab colour", "chroma.fit(chroma.lch_of(v)) keeps the hue and lowers the chroma")
}

## OKLab to its polar form.
fn lch_of(v: Oklab) -> Oklch {
  let hue = math.degrees(math.atan2(v.b, v.a)) % 360
  return {l: v.l, c: math.hypot(v.a, v.b), h: hue}
}

## OKLCH back to its rectangular form.
fn lab_of(v: Oklch) -> Oklab {
  let h = math.radians(v.h)
  return {l: v.l, a: v.c * math.cos(h), b: v.c * math.sin(h)}
}

## A colour in OKLCH.
fn oklch(c: Colour) -> Oklch {
  return lch_of(oklab(c))
}

## The colour of an OKLCH point, which stops the program outside the gamut.
fn from_oklch(v: Oklch) -> Colour {
  return _colour(_linear_of_oklab(lab_of(v)), "this OKLCH colour", "chroma.fit(v) keeps the hue and lowers the chroma")
}

fn _linear_of_oklch(l: num, c: num, h: num) -> Linear {
  return _linear_of_oklab(lab_of({l: l, c: c, h: h}))
}

## The colour with this lightness and hue and the most chroma the display
## can show, found by halving the chroma until it fits. The way to take an
## OKLCH point back inside the gamut without moving its hue. Black and
## white have no chroma to keep, so a lightness past either end lands on
## it.
fn fit(v: Oklch) -> Colour {
  let l = min(max(v.l, 0), 1)
  let high = max(v.c, 0)
  if in_gamut(_linear_of_oklch(l, high, v.h)) {
    return clip(_linear_of_oklch(l, high, v.h))
  }
  let low = 0
  for step in range(0, 24) {
    let mid = (low + high) / 2
    if in_gamut(_linear_of_oklch(l, mid, v.h)) {
      low = mid
    } else {
      high = mid
    }
  }
  return clip(_linear_of_oklch(l, low, v.h))
}

# ---- HSL, the foil -----------------------------------------------------

## A colour in HSL.
fn hsl(c: Colour) -> Hsl {
  let r = c.r / 255
  let g = c.g / 255
  let b = c.b / 255
  let top = max(r, g, b)
  let bottom = min(r, g, b)
  let l = (top + bottom) / 2
  if top == bottom {
    return {h: 0, s: 0, l: l}
  }
  let d = top - bottom
  let s = if l > 0.5 { d / (2 - top - bottom) } else { d / (top + bottom) }
  let h = if top == r {
    (g - b) / d + (if g < b { 6 } else { 0 })
  } else if top == g {
    (b - r) / d + 2
  } else {
    (r - g) / d + 4
  }
  return {h: h * 60 % 360, s: s, l: l}
}

fn _hue_channel(p: num, q: num, t: num) -> num {
  let u = t % 1
  if u < 1 / 6 {
    return p + (q - p) * 6 * u
  }
  if u < 1 / 2 {
    return q
  }
  if u < 2 / 3 {
    return p + (q - p) * (2 / 3 - u) * 6
  }
  return p
}

fn _byte(v: num) -> num {
  return round(min(max(v, 0), 1) * 255)
}

## The colour of an HSL point.
fn from_hsl(v: Hsl) -> Colour {
  let h = v.h / 360
  if v.s == 0 {
    return rgb(_byte(v.l), _byte(v.l), _byte(v.l))
  }
  let q = if v.l < 0.5 { v.l * (1 + v.s) } else { v.l + v.s - v.l * v.s }
  let p = 2 * v.l - q
  return rgb(
    _byte(_hue_channel(p, q, h + 1 / 3)),
    _byte(_hue_channel(p, q, h)),
    _byte(_hue_channel(p, q, h - 1 / 3)),
  )
}

# ---- what a colour is like ---------------------------------------------

## Perceived lightness, OKLab's l, from 0 for black to 1 for white.
fn lightness(c: Colour) -> num {
  return oklab(c).l
}

## Relative luminance, XYZ's y: the light, from 0 to 1. `luma` on a
## Colour is the cheap approximation on encoded channels; this undoes the
## transfer function first.
fn luminance(c: Colour) -> num {
  return xyz(c).y
}

## WCAG 2 contrast between two colours, from 1 to 21. Body text wants
## 4.5, and large text 3. The 0.05 stands for the light a screen
## reflects, which is why black on white is not infinite.
fn contrast(a: Colour, b: Colour) -> num {
  let ya = luminance(a)
  let yb = luminance(b)
  return (max(ya, yb) + 0.05) / (min(ya, yb) + 0.05)
}

## How different two colours look, as the distance between them in
## OKLab. About 0.02 is the smallest step most people notice.
fn distance(a: Colour, b: Colour) -> num {
  let p = oklab(a)
  let q = oklab(b)
  return math.sqrt((p.l - q.l) * (p.l - q.l) + (p.a - q.a) * (p.a - q.a) + (p.b - q.b) * (p.b - q.b))
}

## The grey with the same perceived lightness.
fn grey(c: Colour) -> Colour {
  return clip(_linear_of_oklab({l: lightness(c), a: 0, b: 0}))
}

## The chroma scaled by a factor, at the same lightness and hue, fitted
## to the gamut.
fn saturate(c: Colour, factor: num) -> Colour {
  let v = oklch(c)
  return fit({l: v.l, c: v.c * factor, h: v.h})
}

## The lightness moved by an amount, at the same chroma and hue, fitted
## to the gamut.
fn lighten(c: Colour, amount: num) -> Colour {
  let v = oklch(c)
  return fit({l: v.l + amount, c: v.c, h: v.h})
}

## The hue turned by some degrees, at the same lightness and chroma.
fn rotate(c: Colour, degrees: num) -> Colour {
  let v = oklch(c)
  return fit({l: v.l, c: v.c, h: (v.h + degrees) % 360})
}

# ---- mixing ------------------------------------------------------------

fn _lerp(p: num, q: num, t: num) -> num {
  return p + (q - p) * t
}

## Around the shorter arc. A grey has no hue of its own, so it takes the
## other end's rather than dragging the blend through red.
fn _lerp_hue(p: num, q: num, t: num, grey_p: bool, grey_q: bool) -> num {
  if grey_p {
    return q
  }
  if grey_q {
    return p
  }
  let delta = ((q - p + 180) % 360) - 180
  return (p + delta * t) % 360
}

fn _achromatic(chroma: num) -> bool {
  return chroma < 0.000001
}

## The colour t of the way from a to b, blended in a space. Linear is
## how light mixes, OKLab is how a person sees a blend, and sRGB is what
## a program gets when it interpolates the bytes. A hue takes the
## shorter way round. The result is clipped to the gamut, since a straight
## line between two colours the display can show may leave it in a
## perceptual space.
##
##     mix(colour("#fff"), colour("#00f"), 0.5, "oklab")  #=> #74a3ff
fn mix(a: Colour, b: Colour, t: num, space: Space) -> Colour {
  if space == "srgb" {
    return rgb(round(_lerp(a.r, b.r, t)), round(_lerp(a.g, b.g, t)), round(_lerp(a.b, b.b, t)))
  }
  if space == "linear" {
    let p = linear(a)
    let q = linear(b)
    return clip({r: _lerp(p.r, q.r, t), g: _lerp(p.g, q.g, t), b: _lerp(p.b, q.b, t)})
  }
  if space == "oklab" {
    let p = oklab(a)
    let q = oklab(b)
    return clip(_linear_of_oklab({l: _lerp(p.l, q.l, t), a: _lerp(p.a, q.a, t), b: _lerp(p.b, q.b, t)}))
  }
  if space == "oklch" {
    let p = oklch(a)
    let q = oklch(b)
    let h = _lerp_hue(p.h, q.h, t, _achromatic(p.c), _achromatic(q.c))
    return clip(_linear_of_oklch(_lerp(p.l, q.l, t), _lerp(p.c, q.c, t), h))
  }
  if space == "lab" {
    let p = lab(a)
    let q = lab(b)
    return clip(_linear_of_lab({l: _lerp(p.l, q.l, t), a: _lerp(p.a, q.a, t), b: _lerp(p.b, q.b, t)}))
  }
  let p = hsl(a)
  let q = hsl(b)
  let h = _lerp_hue(p.h, q.h, t, _achromatic(p.s), _achromatic(q.s))
  return from_hsl({h: h, s: _lerp(p.s, q.s, t), l: _lerp(p.l, q.l, t)})
}

## count colours from a to b, blended in a space, ends included.
fn ramp(a: Colour, b: Colour, count: num, space: Space) -> Colour[] {
  if count < 2 {
    fail("ramp wants at least two colours")
  }
  return range(0, count).map(fn(i: num) => mix(a, b, i / (count - 1), space))
}

## count colours around the OKLCH hue circle at one lightness and chroma,
## each fitted to the gamut, so the sweep is as even as the display
## allows.
fn hues(lightness: num, chroma: num, count: num) -> Colour[] {
  if count < 1 {
    fail("hues wants at least one colour")
  }
  return range(0, count).map(fn(i: num) => fit({l: lightness, c: chroma, h: 360 * i / count}))
}

test "the transfer function is its own inverse" {
  assert encode(decode(0.5)) near 0.5
  assert decode(0) == 0
  assert decode(1) near 1
}

test "a colour round trips through every space" {
  let purple = colour("#9b51e0")
  assert from_linear(linear(purple)) == purple
  assert from_xyz(xyz(purple)) == purple
  assert from_oklab(oklab(purple)) == purple
  assert from_oklch(oklch(purple)) == purple
  assert from_lab(lab(purple)) == purple
  assert from_hsl(hsl(purple)) == purple
}

test "white is the origin of OKLab and the D65 point of XYZ" {
  let white = oklab(colour("#fff"))
  assert white.l near 1 within 0.001
  assert white.a near 0 within 0.001
  assert xyz(colour("#fff")).y near 1 within 0.001
  assert xy(colour("#fff")).x near 0.3127 within 0.001
}

test "the primaries land where Ottosson's table says" {
  let red = oklab(colour("#f00"))
  assert red.l near 0.628 within 0.001
  assert red.a near 0.225 within 0.001
  assert red.b near 0.126 within 0.001
}

test "a blend in linear light is brighter than one in bytes" {
  let bytes = mix(colour("#f00"), colour("#0f0"), 0.5, "srgb")
  let light = mix(colour("#f00"), colour("#0f0"), 0.5, "linear")
  assert luminance(light) > luminance(bytes)
}

test "a blend of white and blue keeps its hue in OKLab" {
  let ok = oklch(mix(colour("#fff"), colour("#00f"), 0.5, "oklab")).h
  let blue = oklch(colour("#00f")).h
  assert ok near blue within 3
}

test "out of gamut is refused and fit brings it back" {
  assert fails {
    from_oklch({l: 0.5, c: 0.4, h: 30})
  }
  let fitted = oklch(fit({l: 0.5, c: 0.4, h: 30}))
  assert fitted.h near 30 within 1
  assert fitted.c < 0.4
}

test "the locus holds white and leaves out imaginary colours" {
  assert visible({x: 0.3127, y: 0.3290})
  assert visible({x: 0.64, y: 0.33})
  assert not visible({x: 0.8, y: 0.8})
  assert not visible({x: 0.05, y: 0.9})
  assert visible_span(0.95) == missing
}

test "the gamut at one luminance is a stretch of each row" {
  let span = gamut_span(0.33, 0.2) ?? {low: 0, high: 0}
  assert span.low < 0.3127
  assert span.high > 0.3127
  assert gamut_span(0.33, 0) == missing
  assert gamut_span(-0.1, 0.2) == missing
}

test "wavelengths sweep the hues in order" {
  assert oklch(wavelength(450)).h > oklch(wavelength(650)).h
  assert wavelength(550) == colour("#0f0")
  assert len(ramp(colour("#000"), colour("#fff"), 5, "oklab")) == 5
  assert len(hues(0.7, 0.1, 12)) == 12
}
