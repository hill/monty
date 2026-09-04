---
title: Colour spaces
summary: Linear light, XYZ, OKLab and the blends between them.
order: 8.5
---

A `Colour` is four encoded sRGB channels, which is how a display takes a
colour and how a person writes one down. The `chroma` package is every
other set of numbers for the same light. Each space is a record, so it
destructures and prints like any other value, and nothing here calls a
model.

## Encoded values are not light

A display's bytes are gamma encoded. `decode` undoes the sRGB transfer
function, and `linear` does it for a whole colour.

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

CIE XYZ is the 1931 standard for the three cone responses, with `y` the
luminance. A chromaticity divides the brightness out.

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

OKLab is fitted so that lightness, chroma and hue each mean one thing to
a person. OKLCH is the same space in polar form, and `fit` takes a point
with more chroma than the display has back inside the gamut without
moving its hue.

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

A conversion that leaves the gamut stops the program rather than clipping
in silence.

```monty-error
use "chroma"

print(chroma.from_oklch({l: 0.6, c: 0.4, h: 300}))
```

```text
error: this OKLCH colour is outside the sRGB gamut, linear (0.435, -0.086, 1.710)
  try: chroma.fit(v) keeps the hue and lowers the chroma
```

## Blending

`mix` blends two colours in a named space. Bytes darken in the middle,
linear light keeps the brightness, and OKLab keeps the brightness a
person sees. A list of colours shows as a strip of swatches in a
notebook.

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

`paint` is the one way to make an image without a file. The function runs
once per pixel, with `x` across and `y` down.

```monty
use "chroma"

let ramp = paint(64, 8, fn(x: num, y: num) => chroma.mix(colour("#fff"), colour("#00f"), x / 63, "oklab"))
print(ramp.width, ramp.height, ramp[0, 0], ramp[63, 7])
```

```text
64 8 #ffffff #0000ff
```

## Moving one thing at a time

`lighten`, `saturate` and `rotate` each change one OKLCH coordinate and
leave the other two alone. `grey` keeps the lightness and drops the rest,
`contrast` is the WCAG ratio, and `distance` is how far apart two colours
look.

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
