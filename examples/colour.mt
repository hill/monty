# %% [markdown] introduction
# # Colour, from a hex code to what you see
#
# Three essays, computed rather than illustrated: Jamie Wong's
# [Color: From Hexcodes to Eyeballs](https://jamie-wong.com/post/color/),
# Bartosz Ciechanowski's [Color Spaces](https://ciechanow.ski/color-spaces/),
# and Björn Ottosson's
# [A perceptual color space for image processing](https://bottosson.github.io/posts/oklab/).
# Every number
# on this page is worked out by monty from the formulas in those posts, and
# every strip and chart is painted pixel by pixel. Open it with
# `monty notebook examples/colour.mt` and move the sliders.

# %% setup
use "chroma"
use "math"

let purple = colour("#9b51e0")

## A row of colours painted as a strip, each the same width. A strip of
## 256 steps is a gradient, and a strip of 8 is a quantised one.
fn strip(colours: Colour[]) -> Image {
  let n = len(colours)
  return paint(768, 40, fn(x: num, y: num) => colours[floor(x * n / 768)])
}

purple

# %% [markdown] hex
# ## A hex code is three bytes
#
# `#9b51e0` is `0x9b`, `0x51`, `0xe0`. Dividing by 255 gives the encoded
# sRGB values, which is where Wong's walk from a hex code to an eyeball
# starts.

# %% encoded
[purple.r / 255, purple.g / 255, purple.b / 255]

# %% [markdown] gamma
# ## Encoded values are not light
#
# A display's bytes are gamma encoded, so that the 256 codes sit at
# perceptually even steps rather than at even steps of energy. Undoing it
# is the sRGB transfer function^[The join at 0.04045 is where the linear
# toe meets the curve, chosen so the two pieces meet without a step.]:
#
# $$ C_"linear" = cases(C / 12.92 "if" C <= 0.04045, ((C + 0.055) / 1.055)^2.4 "otherwise") $$
#
# The first line below is the formula by hand, the second is the package.

# %% decode
let v = purple.r / 255
[math.pow((v + 0.055) / 1.055, 2.4), chroma.decode(v)]

# %% linear
chroma.linear(purple)

# %% [markdown] codes
# ## Where the codes go
#
# Ciechanowski's point about dark greys: the first fifteen 8-bit codes,
# read as encoded sRGB, are all nearly black, because the encoding spends
# its codes where the eye can tell them apart. The same fifteen codes read
# as linear light jump far apart, which is why a linear 8-bit image posterises
# in its shadows.

# %% srgb-codes
chroma.ramp(colour("#000"), colour("#0e0e0e"), 15, "srgb")

# %% linear-codes
range(0, 15).map(fn(i: num) => chroma.clip({r: i / 255, g: i / 255, b: i / 255}))

# %% [markdown] three-bits
# Wong's three-bit example. Both strips quantise light to eight levels. The
# first stores the level as energy, so the bright end is wasted and the dark
# end coarse. The second stores the square root and squares it back, and the
# eight steps look nearly even.

# %% linear-quantised
strip(range(0, 8).map(fn(i: num) => chroma.clip({r: i / 8, g: i / 8, b: i / 8})))

# %% gamma-quantised
strip(range(0, 8).map(fn(i: num) => chroma.clip({r: i * i / 64, g: i * i / 64, b: i * i / 64})))

# %% [markdown] gradients
# ## A gradient in bytes and a gradient in light
#
# Interpolating the bytes from red to green darkens in the middle, because
# the midpoint byte is a quarter of the light. Interpolating linear light
# keeps the brightness. Interpolating in OKLab keeps the brightness as a
# person sees it.

# %% blend
let t = slider(0, 1, value: 0.5, step: 0.01, label: "Blend")
[
  chroma.mix(colour("#f00"), colour("#0f0"), t, "srgb"),
  chroma.mix(colour("#f00"), colour("#0f0"), t, "linear"),
  chroma.mix(colour("#f00"), colour("#0f0"), t, "oklab"),
]

# %% gradient-bytes
strip(chroma.ramp(colour("#f00"), colour("#0f0"), 256, "srgb"))

# %% gradient-light
strip(chroma.ramp(colour("#f00"), colour("#0f0"), 256, "linear"))

# %% gradient-oklab
strip(chroma.ramp(colour("#f00"), colour("#0f0"), 256, "oklab"))

# %% [markdown] xyz
# ## What the eye measures
#
# Three cone responses reduce any spectrum to three numbers. CIE XYZ is the
# 1931 standard for those three, with Y the luminance, and every
# matrix-based colour space is a linear transform of it. Chromaticity
# divides the brightness out, leaving the hue and saturation as a point.

# %% xyz-of-purple
{xyz: chroma.xyz(purple), xy: chroma.xy(purple), lms: chroma.lms(purple)}

# %% [markdown] spectrum
# The colour matching functions say how much X, Y and Z one wavelength of
# light adds. Sweep them from 380 to 700 nanometres and the chromaticities
# trace the spectral locus. No wavelength is inside the display's gamut, so
# the strip below keeps each hue and lets the saturation go.

# %% spectrum-strip
range(380, 700, 4).map(fn(nm: num) => chroma.wavelength(nm))

# %% locus
range(380, 700, 40).map(fn(nm: num) => chroma.chromaticity(chroma.cmf(nm)))

# %% [markdown] diagram
# ## The chromaticity diagram
#
# Every chromaticity inside the locus, painted at one luminance. The bright
# triangle is the sRGB gamut, the colours the display can show. The dimmed
# region is visible but out of reach, which is the cyan and violet every
# monitor lacks. Raise the luminance and watch the triangle shrink, because
# a gamut is a solid and the triangle is one slice of it.
#
# The locus is convex, so each row of the picture is one stretch of visible
# chromaticities and one stretch the display can show. The rows are worked
# out once, and each edge blends over the pixel it crosses rather than
# switching at it, which is what keeps the edges from looking stepped.

# %% luminance
let luminance = slider(0.05, 1, value: 0.3, step: 0.05, label: "Luminance")
luminance

# %% rows
## The light at a chromaticity, whatever the gamut says.
fn light(x: num, y: num) -> chroma.Linear {
  return chroma.linear_of_xyz(chroma.xyz_of_xy({x: x, y: y}, luminance))
}

## One row of the diagram: the visible stretch, the stretch the display can
## show, and the light at the left edge with its change per unit of x. The
## light is linear in x along a row, so a pixel needs only a multiply.
fn row_of(py: num) -> {visible: chroma.Span?, shown: chroma.Span?, at: chroma.Linear, step: chroma.Linear} {
  let y = 0.9 - py / 400
  if y <= 0 {
    return {visible: missing, shown: missing, at: {r: 0, g: 0, b: 0}, step: {r: 0, g: 0, b: 0}}
  }
  let at = light(0, y)
  let after = light(1, y)
  return {
    visible: chroma.visible_span(y),
    shown: chroma.gamut_span(y, luminance),
    at: at,
    step: {r: after.r - at.r, g: after.g - at.g, b: after.b - at.b},
  }
}

let rows = range(0, 360).map(fn(py: num) => row_of(py))

## How much of a pixel one pixel wide at x lies inside a stretch, from 0
## outside to 1 inside, ramping across the pixel each end falls in.
fn inside(x: num, span: chroma.Span?, size: num) -> num {
  return match span {
    missing => 0
    s => min(max((x - s.low) / size + 0.5, 0), 1) * min(max((s.high - x) / size + 0.5, 0), 1)
  }
}

len(rows)

# %% chromaticity-diagram
# Each pixel is dimmed outside the gamut, then faded to the white page
# across the pixel where it crosses the locus.
paint(320, 360, fn(px: num, py: num) -> Colour {
  let row = rows[py]
  let x = px / 400
  let visible = inside(x, row.visible, 1 / 400)
  if visible == 0 {
    return colour("#fff")
  }
  let shown = 0.3 + 0.7 * inside(x, row.shown, 1 / 400)
  let r = 1 + ((row.at.r + row.step.r * x) * shown - 1) * visible
  let g = 1 + ((row.at.g + row.step.g * x) * shown - 1) * visible
  let b = 1 + ((row.at.b + row.step.b * x) * shown - 1) * visible
  return chroma.clip({r: r, g: g, b: b})
})

# %% [markdown] oklab
# ## OKLab: numbers that match perception
#
# Ottosson fitted a space so that lightness, chroma and hue each mean one
# thing to a person. `l` runs 0 to 1, `a` green to red, `b` blue to yellow,
# and OKLCH is the same space in polar form.

# %% oklab-of-purple
{oklab: chroma.oklab(purple), oklch: chroma.oklch(purple)}

# %% [markdown] hue-sweeps
# A sweep of hues at one OKLCH lightness and chroma looks even. The same
# sweep in HSL at "50% lightness" is not, with yellow and cyan far lighter
# than blue. The third strip is the HSL sweep with its hue and chroma taken
# away, which is the lightness a person sees in it.

# %% oklch-sweep
chroma.hues(0.7, 0.12, 36)

# %% hsl-sweep
range(0, 36).map(fn(i: num) => chroma.from_hsl({h: i * 10, s: 1, l: 0.5}))

# %% hsl-lightness
range(0, 36).map(fn(i: num) => chroma.grey(chroma.from_hsl({h: i * 10, s: 1, l: 0.5})))

# %% [markdown] blue
# Ottosson's test: blend white into blue. CIELAB and HSL drift through
# purple on the way, and OKLab holds the hue.

# %% white-to-blue-lab
strip(chroma.ramp(colour("#fff"), colour("#00f"), 256, "lab"))

# %% white-to-blue-hsl
strip(chroma.ramp(colour("#fff"), colour("#00f"), 256, "hsl"))

# %% white-to-blue-oklab
strip(chroma.ramp(colour("#fff"), colour("#00f"), 256, "oklab"))

# %% [markdown] picker
# ## A perceptual picker
#
# Three sliders in OKLCH. When the chroma asks for more than the display
# has at that lightness and hue, `fit` keeps the hue and lowers the chroma,
# which is what an honest picker does instead of clipping the bytes.

# %% controls
let l = slider(0, 1, value: 0.6, step: 0.01, label: "Lightness")
let c = slider(0, 0.37, value: 0.2, step: 0.01, label: "Chroma")
let h = slider(0, 360, value: 300, step: 1, label: "Hue")
[l, c, h]

# %% picked
chroma.fit({l: l, c: c, h: h})

# %% [markdown] manipulation
# ## Manipulating a colour perceptually
#
# Each of these moves one OKLCH coordinate and leaves the other two alone,
# so a palette built this way holds together.

# %% palette
[
  purple,
  chroma.lighten(purple, 0.2),
  chroma.lighten(purple, -0.2),
  chroma.saturate(purple, 1.6),
  chroma.saturate(purple, 0.4),
  chroma.rotate(purple, 180),
  chroma.grey(purple),
]

# %% lightness-scale
chroma.ramp(colour("#000"), colour("#fff"), 12, "oklab")

# %% [markdown] measure
# `lightness` is OKLab's `l`, `luminance` is the light itself, `contrast`
# is the WCAG ratio a designer checks text against, and `distance` is how
# far apart two colours look, where about 0.02 is the smallest step most
# people notice.

# %% measures
{
  lightness: chroma.lightness(purple),
  luminance: chroma.luminance(purple),
  on_white: chroma.contrast(purple, colour("#fff")),
  on_black: chroma.contrast(purple, colour("#000")),
  from_navy: chroma.distance(purple, colour("#1e1e2e")),
}
