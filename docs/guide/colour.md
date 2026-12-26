---
title: Colour spaces
summary: Linear light, XYZ, OKLab and the blends between them.
order: 8.5
---

A `Colour` stores four gamma-encoded sRGB channels, which match what displays
expect and what people normally write. The `chroma` package converts between
sRGB and other colour spaces that represent the same light. Each colour space
is represented as an ordinary record that you can print and destructure, and
none of these functions call a model.

## Encoded values are not light

Display byte values are gamma-encoded rather than proportional to light
intensity. `chroma.decode` reverses the sRGB transfer function for a single
channel, and `chroma.linear` does it for all three RGB channels of a colour.

```monty
use "chroma"

let purple = colour("#9b51e0")
print(chroma.decode(0.5))
print(chroma.linear(purple))
```

```text
0.214041
{r: 0.327778, g: 0.0822827, b: 0.745404}
```

## What the eye measures

CIE XYZ is the 1931 standard representing the eye's three cone responses,
where `y` is relative luminance. Chromaticity (`chroma.xy`) normalises out
overall brightness so that only hue and saturation remain.

```monty
use "chroma"

let purple = colour("#9b51e0")
print(chroma.xy(purple))
print(chroma.luminance(purple))
```

```text
{x: 0.248028, y: 0.151209}
0.182354
```

## What a person sees

OKLab is a perceptually uniform colour space designed so that lightness,
chroma, and hue correspond closely to human vision. OKLCH expresses the same
space in polar coordinates. If a colour has more chroma than sRGB can
display, `chroma.fit` reduces its chroma to fit inside the gamut while
preserving its hue.

```monty
use "chroma"

let purple = colour("#9b51e0")
print(chroma.oklch(purple))
print(chroma.fit({l: 0.6, c: 0.4, h: 300}))
```

```text
{l: 0.591647, c: 0.210519, h: 304.505}
#9c43ff
```

If a conversion falls outside the sRGB gamut, Monty stops with an error
instead of silently clipping the colour channels.

```monty-error
use "chroma"

print(chroma.from_oklch({l: 0.6, c: 0.4, h: 300}))
```

```text
error: this OKLCH colour is outside the sRGB gamut, linear (0.435, -0.086, 1.71); chroma.fit(v) keeps the hue and lowers the chroma
```

## Blending

`chroma.mix` interpolates between two colours in a chosen colour space. Mixing
gamma-encoded sRGB bytes produces dark midpoints; mixing in `linear` preserves
physical light intensity; mixing in `oklab` preserves perceived brightness. A
list of colours renders as a strip of swatches in a notebook.

```monty
use "chroma"

let red = colour("#f00")
let green = colour("#0f0")
print(chroma.mix(red, green, 0.5, "srgb"))
print(chroma.mix(red, green, 0.5, "linear"))
print(chroma.mix(red, green, 0.5, "oklab"))
print(chroma.ramp(colour("#000"), colour("#fff"), 4, "oklab"))
```

```text
#808000
#bcbc00
#d0a800
[#000000, #363636, #949494, #ffffff]
```

## Painting

`paint` creates an image in memory without loading a file. It calls your
function once for each pixel, passing `x` across and `y` down.

```monty
use "chroma"

let ramp = paint(64, 8, fn(x: num, y: num) => chroma.mix(colour("#fff"), colour("#00f"), x / 63, "oklab"))
print(ramp.width, ramp.height, ramp[0, 0], ramp[63, 7])
```

```text
64 8 #ffffff #0000ff
```

## Moving one thing at a time

`lighten`, `saturate`, and `rotate` each adjust a single OKLCH coordinate
without changing the other two. `grey` preserves lightness while setting
chroma to zero. `contrast` computes the WCAG contrast ratio, and `distance`
measures perceptual colour difference.

```monty
use "chroma"

let purple = colour("#9b51e0")
print(chroma.grey(purple), chroma.rotate(purple, 180))
print(chroma.contrast(purple, colour("#fff")))
```

```text
#7e7e7e #6b8c00
4.51897
```
