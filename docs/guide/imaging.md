---
title: Imaging
summary: Filters, objects, lanes and channels, measured in real units.
order: 8.5
---

The `imaging` package helps you measure features in scientific images such as
micrographs, gels, and colony plates. Every operation in this package performs
deterministic arithmetic directly on pixel values without calling a machine
learning model.

## Images of numbers

An `Image` stores four 8-bit colour channels for display, whereas a `Grey`
stores one numeric value per pixel for measurement. `imaging.open` reads
greyscale PNG and TIFF files up to 64 bits deep and preserves the exact stored
pixel values.

```monty
use "imaging"

fn load(path: str) -> num {
  let first = imaging.open(path)
  let third = imaging.open(path, page: 2)
  let green = imaging.open("colour.tif", channel: 1)
  return imaging.about(path).pages
}
```

Use `imaging.stack` to load all pages of a multi-page TIFF at once. Use
`imaging.luma` or `imaging.channel` to convert an `Image` (including any JPEG)
into a `Grey`. Keep in mind that lossy JPEG compression alters exact pixel
values, which makes JPEGs approximate for quantitative measurement.

Some TIFF files use an inverted convention where 0 represents white.
`imaging.open` automatically inverts integer values when reading those files
so that higher numbers always represent brighter pixels.

## Scale

An unscaled image measures all lengths in pixels. Call `scaled` to assign the
physical size of each pixel. After that, all lengths, radii, and areas carry
that unit in their types.

```monty
use "imaging"

let raw = imaging.blank(80, 60).disc(25, 30, 12, 200).disc(60, 30, 8, 200)
let cells = raw.scaled(0.5 as num[um])
let found = cells.above(100).label().shapes()
let area: num[um^2] = found.area.sum()
print(raw.above(100).covered(), area)
```

```text
638 159.5
```

Once an image has a physical scale, passing a plain number without a unit is a
type error. This prevents you from confusing pixel distances with physical
distances such as micrometres.

```monty-error
use "imaging"

let cells = imaging.blank(80, 60).scaled(0.5 as num[um])
cells.gaussian(2)
```

```text
error (line 4, col 16): argument wants num[um], got num
  try: 2 as num[um]
```

`imaging.pixel_size(path)` returns the pixel size in micrometres from a TIFF
header, or `missing` if the file does not include one. A scaled image has
type `imaging.Grey[num[um]]`, while an unscaled image has type
`imaging.Grey[num]`.

Coordinates start at the centre of the top-left pixel, with x increasing to
the right and y increasing downward.

## From light to objects

A standard segmentation pipeline subtracts uneven background light, applies
light smoothing if needed, selects a threshold, and separates touching
objects.

```monty
use "imaging"

let light = imaging.draw(100, 60, fn(x: num, y: num) => 100 + x)
let photo = light.disc(30, 30, 10, 500).disc(47, 30, 10, 500).disc(80, 30, 6, 400)

let flat = photo.subtract(photo.background(12))
let objects = flat.above(flat.otsu()).split()
print(objects.count, "objects")
for o in objects.measure(flat) {
  print(o.label, o.area, round(o.x), round(o.mean), o.touches_edge)
}
```

```text
3 objects
1 307 30 367 false
2 307 47 349 false
3 113 80 219 false
```

| Step | Choices |
|---|---|
| Smooth | `gaussian`, `median`, `local_mean` |
| Edges and spots | `gradient`, `laplacian`, `maxima` |
| Background | `background(radius)`, or `by: "median"` for a noisy image |
| Threshold | `above(value)`, `otsu`, `li`, `above_local` |
| Tidy a mask | `erode`, `dilate`, `opening`, `closing`, `fill_holes` |
| Number objects | `label`, `split`, `watershed` |
| Choose objects | `keep`, `without_edge`, `without_small` |

Always measure intensities on the original (or background-subtracted) image
rather than on a smoothed copy that you used to detect the object boundaries.

Spatial filters mirror pixel values across the image boundaries. On binary
masks, pixels outside the image are ignored rather than treated as background.
This keeps morphological operations from eroding objects that touch the edge.

`split` separates touching objects at narrow necks. The `depth` parameter
controls how much wider each side must be than the neck (measured in
half-width). Increase `depth` if rough object outlines are being split into
too many pieces.

## Check by eye

`picture` stretches pixel contrast for display without modifying the
underlying measurement data. `overlay` draws each object's outline and label
number on top of that image, and `save` writes the result as a PNG file.

```monty
use "imaging"

fn check(g: imaging.Grey[num], objects: imaging.Labels[num], path: str) {
  objects.overlay(g.picture()).save(path)
}
```

After you filter the measurement table, you can apply the same selection to
the labelled image by calling `objects.keep(table.label)`.

## How sure is the count

Object counts often change depending on the threshold that you choose.
`sweep` reports the count across a range of thresholds. A reliable count stays
roughly flat over a wide interval.

```monty
use "imaging"

let plate = imaging.blank(90, 30).disc(15, 15, 6, 200).disc(45, 15, 6, 120).disc(75, 15, 6, 60)
for step in plate.sweep([20, 50, 100, 150]) {
  print(step.threshold, step.count)
}
```

```text
20 3
50 3
100 2
150 1
```

If you represent an uncertain threshold as a distribution, `count_above`
returns the resulting object count as a distribution as well. You must then
state your required confidence level with `@` before branching on that count
in an `if` statement.

```monty
use "imaging"

seed(1)
let plate = imaging.blank(90, 30).disc(15, 15, 6, 200).disc(45, 15, 6, 120).disc(75, 15, 6, 60)
let colonies = plate.count_above(25 to 45)
if (colonies >= 3) @ 0.95 {
  print("three or more")
}
```

```text
three or more
```

This uncertainty reflects only your choice of threshold. Sampling variation
between replicate plates is separate and can be analysed with `stats`. Neither
`sweep` nor `count_above` splits touching objects. To include splitting at
each threshold, run
`limits.map(fn(t: num) => g.above(t).split().count)`.

## Lanes and lines

`down` averages pixel intensities horizontally across a lane to produce a
vertical profile. `imaging.bands` locates peaks along that profile and
integrates the signal in each band above a straight baseline connecting its
endpoints.

```monty
use "imaging"

let gel = imaging.draw(20, 60, fn(x: num, y: num) => 10 + 90 / (1 + (y - 20) ** 2) + 30 / (1 + (y - 45) ** 2))
let found = imaging.bands(gel.down(from: 5, to: 15), prominence: 5)
print(found.at.map(fn(y: num) => round(y)))
print(round(found.amount[0] / found.amount[1], 1))
```

```text
Column[20, 45]
3
```

For dark bands on a light background, invert the image first with
`g.linear(-1, 65535)`. Use `across` to generate a horizontal profile that
locates the lanes, and use `profile` to sample intensity along an arbitrary
line segment.

Because `bands` and `peaks` operate on plain tables and lists rather than
imaging-specific types, call them as package functions (`imaging.bands(...)`,
`imaging.peaks(...)`) instead of methods.

## Two channels

```monty
use "imaging"

let red = imaging.blank(60, 20).disc(10, 10, 4, 100).disc(30, 10, 4, 100)
let green = imaging.blank(60, 20).disc(30, 10, 4, 80)
let shared = red.manders(green)
print(shared.first, shared.second, round(red.pearson(green), 2))
```

```text
0.5 1 0.69
```

`manders` computes the fraction of each channel's intensity that overlaps with
nonzero pixels in the other channel. Because background noise counts as
signal, subtract the background first and pass explicit thresholds for both
channels. See `demos/imaging/overlap.mt` for an example of how unfiltered
background distorts the result.

## Where conventions differ

| Measure | Monty (`imaging`) | Other tools |
|---|---|---|
| Perimeter | Crofton's formula over 4 directions (accurate within 1% for a disc and 5% below a square's four-side sum) | scikit-image's `perimeter` traces the border; its `perimeter_crofton(directions=4)` matches Monty. |
| Circularity | `4 * pi * area / perimeter ** 2`, which can exceed 1 for very small objects | ImageJ caps the value at 1. |
| Orientation | Degrees anticlockwise from the x-axis to the major axis | scikit-image returns radians from the vertical axis. |
| Gradient | Change in intensity per pixel | `scipy.ndimage.sobel` returns values 8 times larger. |
| Connectivity | Diagonal neighbours belong to the same object unless you pass `diagonal: false` | `scipy.ndimage.label` excludes diagonal neighbours by default. |
| `median` and `local_mean` | Square window extending `radius` pixels in each direction | ImageJ uses a circular window. |
| Otsu | One bin per integer value, or 65,536 bins for non-integer values | scikit-image uses 256 bins for non-integer values. |

## What it costs

On a 20-megapixel image, most operations finish in under a second on a typical
laptop. `count_above` takes roughly two seconds, and a full-image `watershed`
takes roughly five seconds.

Each pixel is stored as a `num` (8 bytes), meaning a 20-megapixel image uses
160 MB of memory. `imaging.draw` invokes a callback function for every pixel
and is intended only for small test images.
