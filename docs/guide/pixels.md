---
title: Pixels
summary: Extent, colours and exact comparison, with no model involved.
order: 8
---

The [Media](/docs/media) guide covers model-based queries such as detection
and OCR. This page covers the exact properties of an image: its dimensions and
the colour of each pixel. While `find` produces an uncertain estimate,
`img[0, 0]` reads an exact value directly from the image data.

Nothing on this page calls a model, incurs inference cost, or returns a
`Dist`.

## Extent

```monty
let chart = image("examples/chart.ppm")

print(chart.width, chart.height)
```

```text
8 6
```

`width` and `height` are attributes because they only read the file header.
Operations that decode pixel data are written as methods.

## Reading pixels

Indexing takes two coordinates: `x` first and `y` second. Each coordinate can
be a single index or a slice, and **using a single index removes that axis**.

| Keys | Result |
|---|---|
| `img[x, y]` | `Colour` |
| `img[x0:x1, y]` | `Colour[]`, a row |
| `img[x, y0:y1]` | `Colour[]`, a column |
| `img[x0:x1, y0:y1]` | `Image`, a view |

```monty
let chart = image("examples/chart.ppm")

print(chart[0, 0])
print(chart[0:4, 0])
print(chart[0, 0:4])
print(chart[2:5, 1:4])
```

```text
#e9e6f3
[#e9e6f3, #8a8895, #1e1e2e, #1e1e2e]
[#e9e6f3, #e9e6f3, #e9e6f3, #e9e6f3]
<image chart.ppm[2,1 5,4]>
```

This follows the same rule as strings, where `s[3]` returns a single character
and `s[3:9]` returns a substring. You can omit either bound of a slice; for
example, `chart[:, 0]` returns an entire row.

Out-of-bounds indices and fractional indices both stop the program with an
error. Reading at position 1.5 would require choosing a resampling rule, and
Monty makes you handle that explicitly. Slice bounds clamp to the image edges,
just like list slices.

## Colour

A `Colour` stores four integer channels (red, green, blue, and alpha) from 0
to 255 and prints as CSS hex.

```monty
let ink = rgb(30, 30, 46)

print(ink, ink.r, ink.g, ink.b, ink.a)
print(ink == colour("#1e1e2e"), ink.hex)
```

```text
#1e1e2e 30 30 46 255
true #1e1e2e
```

`colour` accepts `#rgb`, `#rgba`, `#rrggbb`, and `#rrggbbaa` strings. Monty
does not have a bare `#hex` literal syntax because `#` starts a comment. The
alpha channel is always preserved, and non-opaque colours print their fourth
hex byte.

```monty
print(colour("#abc"), rgb(30, 30, 46, 128))
```

```text
#aabbcc #1e1e2e80
```

`luma` measures perceived brightness using the Rec. 709 weighted sum of the
gamma-encoded channels. It is called luma rather than luminance because true
relative luminance requires decoding the sRGB transfer function first. Use
`chroma.luminance` from the [colour spaces](/docs/colour) page when you need
relative luminance.

```monty
print(round(colour("#ffffff").luma), round(colour("#8a8895").luma))
```

```text
255 137
```

## Comparing with a tolerance

Use `==` to compare two colours for exact equality. Two renders of the same
chart rarely match byte-for-byte because anti-aliasing, quantisation, and GPU
rounding often shift a channel by 1 or 2. Use `near ... within` to state the
maximum allowed difference.

```monty
print(colour("#1e1e2e") near colour("#1e1e30") within 2)
print(colour("#1e1e2e") near colour("#1e1e30") within 1)
```

```text
true
false
```

Monty measures distance as the largest difference across the four channels.
Unlike floating-point numbers, colours have no default tolerance because
acceptable rendering variation depends on your test rather than a fixed
numerical limit. You must therefore pass `within` explicitly.

```monty-error
print(colour("#1e1e2e") near colour("#1e1e30"))
```

```text
error (line 1, col 25): two colours have no default tolerance, state one
  try: near colour("#1e1e2e") within 3
```

You can compare whole images the same way for visual regression (golden)
tests. Both images must have the same dimensions, and every pixel must fall
within the specified tolerance.

```monty
let chart = image("examples/chart.ppm")

print(chart near chart[0:8, 0:6] within 0)
```

```text
true
```

Monty rejects `==` between two images. Decoding and comparing entire image
buffers is expensive, and you should use `near ... within` to make both the
cost and the tolerance explicit.

```monty-error
let chart = image("examples/chart.ppm")

print(chart == chart)
```

```text
error (line 3, col 13): two images do not compare with ==
  try: a near b within 0
```

When an image assertion fails, Monty reports how many pixels exceeded the
tolerance and shows the coordinates and colour values of the worst mismatch.
That gives you actionable feedback instead of just printing two filenames.

```text
assert image("shot.png") near image("golden.png") within 2
  4712 of 480000 pixels differ by more than 2
  worst at 48,151: #e9e6f3 against #1e1e2e
```

## Counting

`pixels()` decodes a view into a flat list in row-major order. `tally()`
counts how often each value appears and returns the results from most frequent
to least frequent. Ties preserve first-seen order so that results remain
deterministic in tests.

```monty
let chart = image("examples/chart.ppm")

for {value, count} in chart.pixels().tally() {
  print(value, count)
}
```

```text
#e9e6f3 21
#1e1e2e 21
#8a8895 6
```

You can also call `tally()` on any list of value-comparable elements (`num`,
`str`, `bool`, `dur`, or `Colour`).

```monty
print(["b", "a", "b"].tally())
```

```text
[{value: "b", count: 2}, {value: "a", count: 1}]
```

## Views keep their source

A rectangular slice returns a view without decoding the image. The view
remembers its origin in the source file, which you can read with `x` and `y`.
Slicing a view uses coordinates relative to that view, just like slicing a
string.

```monty
let chart = image("examples/chart.ppm")
let corner = chart[2:5, 1:4]

print(corner.x, corner.y, corner.width, corner.height)
print(corner[0, 0] == chart[2, 1])
```

```text
2 1 3 3
true
```

## Where the two layers meet

A model's label is uncertain, but the bounding box that it returns points to
exact pixels in the image. You can combine both layers by inspecting the exact
pixel values inside a detected region.

```monty
let shot = image("examples/note.png")
let found = shot.find("the sidebar")[0]

print(found.width, found.height)
print(found[0, 0] == shot[found.x, found.y])
```

A detected region exposes `x`, `y`, `width`, and `height` like any other view.
Direct access to the detection label and confidence score on that joined type
is planned in `docs/proposals/spatial.md`.

## Saving

`save` writes an image or view to disk as a PNG file.

```monty
let chart = image("examples/chart.ppm")
chart[2:5, 1:4].save("/tmp/corner.png")
print(image("/tmp/corner.png") near chart[2:5, 1:4] within 0)
```

```text
true
```

See [Imaging](/docs/imaging) for measuring scientific images with higher bit
depth and physical units.

## What it costs

`width`, `height`, `x`, and `y` only read the image header. Indexing decodes
the image once and caches the buffer for the rest of the run. That lets you
loop over a band of pixels without paying to decode the file on every
iteration. Calling `pixels()` on a full 4K image allocates eight million
values. Slice down to the region that you need before calling `pixels()` when
you only want a summary.

Image comparison scans rows as raw bytes and inspects individual pixels only
in rows that differ. A passing golden test stays fast, and a failing test
does extra work only where differences exist.

Decoding PNG, JPEG, and 8-bit PPM files requires no external tools.
