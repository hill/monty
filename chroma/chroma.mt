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
# Nothing here calls a model. A conversion that leaves the display's
# gamut stops the program, and `clip` and `fit` are the two ways to ask
# for the nearest colour it can show.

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

## One encoded sRGB channel, 0 to 1, as linear light.
##
##     decode(0.5)  #=> 0.214041
native fn decode(v: num) -> num

## Linear light, 0 to 1, as one encoded sRGB channel.
native fn encode(v: num) -> num

## A colour as linear light.
native fn linear(c: Colour) -> Linear

## The colour of some linear light, which stops the program when the light
## is outside the sRGB gamut.
native fn from_linear(l: Linear) -> Colour

## Whether the display can show this linear light.
native fn in_gamut(l: Linear) -> bool

## The nearest colour the display can show, each channel clamped to the
## gamut on its own. Cheap, and it can shift the hue; [fit] keeps it.
native fn clip(l: Linear) -> Colour

## A colour in CIE XYZ.
native fn xyz(c: Colour) -> Xyz

## The colour of an XYZ point, which stops the program outside the gamut.
native fn from_xyz(t: Xyz) -> Colour

## The linear light of an XYZ point, whatever the gamut says.
native fn linear_of_xyz(t: Xyz) -> Linear

## The chromaticity of an XYZ point.
native fn chromaticity(t: Xyz) -> Xy

## A colour's chromaticity.
native fn xy(c: Colour) -> Xy

## The XYZ point with this chromaticity and luminance.
native fn xyz_of_xy(point: Xy, luminance: num) -> Xyz

## The CIE 1931 colour matching functions at one wavelength in nanometres:
## how much of X, Y and Z a unit of that light adds, from the standard
## observer's table. Plotting the chromaticity of each visible wavelength
## draws the spectral locus.
native fn cmf(wavelength: num) -> Xyz

## Whether a chromaticity is a colour at all: inside the spectral locus,
## closed by the line of purples, some light has it, and outside none
## does.
native fn visible(point: Xy) -> bool

## How much of a box of width [size] around a chromaticity lies inside the
## locus, from 0 to 1. A painted diagram blends its edge by this rather
## than switching at it, which is what stops the edge looking stepped.
native fn coverage(point: Xy, size: num) -> num

## How much of that box the display can show at a luminance, from 0 to 1.
native fn gamut_coverage(point: Xy, luminance: num, size: num) -> num

## The hue of one wavelength as the display shows it, at full brightness.
## No spectral colour is inside the gamut, so this keeps the hue and lets
## the saturation go.
native fn wavelength(nm: num) -> Colour

## The cone responses OKLab starts from.
native fn lms(c: Colour) -> Lms

## A colour in OKLab.
native fn oklab(c: Colour) -> Oklab

## The colour of an OKLab point, which stops the program outside the gamut.
native fn from_oklab(v: Oklab) -> Colour

## A colour in OKLCH.
native fn oklch(c: Colour) -> Oklch

## The colour of an OKLCH point, which stops the program outside the gamut.
native fn from_oklch(v: Oklch) -> Colour

## OKLab to its polar form.
native fn lch_of(v: Oklab) -> Oklch

## OKLCH back to its rectangular form.
native fn lab_of(v: Oklch) -> Oklab

## The colour with this lightness and hue and the most chroma the display
## can show. The way to take an OKLCH point back inside the gamut without
## moving its hue.
native fn fit(v: Oklch) -> Colour

## A colour in CIELAB.
native fn lab(c: Colour) -> Lab

## The colour of a CIELAB point, which stops the program outside the gamut.
native fn from_lab(v: Lab) -> Colour

## A colour in HSL.
native fn hsl(c: Colour) -> Hsl

## The colour of an HSL point.
native fn from_hsl(v: Hsl) -> Colour

## Perceived lightness, OKLab's l, from 0 for black to 1 for white.
native fn lightness(c: Colour) -> num

## Relative luminance, XYZ's y: the light, from 0 to 1. `luma` on a
## Colour is the cheap approximation on encoded channels; this undoes the
## transfer function first.
native fn luminance(c: Colour) -> num

## WCAG 2 contrast between two colours, from 1 to 21. Body text wants
## 4.5, and large text 3.
native fn contrast(a: Colour, b: Colour) -> num

## How different two colours look, as the distance between them in
## OKLab. About 0.02 is the smallest step most people notice.
native fn distance(a: Colour, b: Colour) -> num

## The grey with the same perceived lightness.
native fn grey(c: Colour) -> Colour

## The chroma scaled by a factor, at the same lightness and hue, fitted
## to the gamut.
native fn saturate(c: Colour, factor: num) -> Colour

## The lightness moved by an amount, at the same chroma and hue, fitted
## to the gamut.
native fn lighten(c: Colour, amount: num) -> Colour

## The hue turned by some degrees, at the same lightness and chroma.
native fn rotate(c: Colour, degrees: num) -> Colour

## The colour t of the way from a to b, blended in a space. Linear is
## how light mixes, OKLab is how a person sees a blend, and sRGB is what
## a program gets when it interpolates the bytes. A hue takes the
## shorter way round.
##
##     mix(colour("#fff"), colour("#00f"), 0.5, "oklab")  #=> #74a3ff
native fn mix(a: Colour, b: Colour, t: num, space: Space) -> Colour

## count colours from a to b, blended in a space, ends included.
native fn ramp(a: Colour, b: Colour, count: num, space: Space) -> Colour[]

## count colours around the OKLCH hue circle at one lightness and chroma,
## each fitted to the gamut.
native fn hues(lightness: num, chroma: num, count: num) -> Colour[]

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

test "a blend of white and blue keeps its hue in OKLab and drifts in HSL" {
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

test "wavelengths sweep the hues in order" {
  assert oklch(wavelength(450)).h > oklch(wavelength(650)).h
  assert len(ramp(colour("#000"), colour("#fff"), 5, "oklab")) == 5
  assert len(hues(0.7, 0.1, 12)) == 12
}
