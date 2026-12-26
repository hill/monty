---
title: Imaging
summary: Filters, objects, lanes and channels, measured in real units.
order: 8.5
---

`use "imaging"` measures what is in a scientific image, such as a micrograph, a
gel or a plate of colonies. Everything on this page is arithmetic on pixels, and
nothing asks a model.

## Images of numbers

An `Image` has four channels of 8 bits, for looking at. A `Grey` has one number
for each pixel, for measuring. `open` reads a greyscale PNG or TIFF of up to 64
bits and leaves every value as it was stored.

```monty
use "imaging"

fn load(path: str) -> num {
  let first = imaging.open(path)
  let third = imaging.open(path, page: 2)
  let green = imaging.open("colour.tif", channel: 1)
  return imaging.about(path).pages
}
```

`imaging.stack` reads every page at once. `imaging.luma` and `imaging.channel`
make a `Grey` from any `Image`. A JPEG has to come in that way, and its values are
only near what was measured.

Some TIFFs call white 0. Their whole numbers are turned over as they are read,
so a larger value is always lighter.

## Scale

An image starts with no scale, and every length is a number of pixels. `scaled`
says how big a pixel is. Lengths and areas then carry the unit.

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

A bare number is then refused, because it does not say whether it means pixels.

```monty-error
use "imaging"

let cells = imaging.blank(80, 60).scaled(0.5 as num[um])
cells.gaussian(2)
```

```text
error (line 4, col 16): argument wants num[um], got num
  try: 2 as num[um]
```

`imaging.pixel_size(path)` gives the micrometres that a TIFF states, or
`missing`. The type of a scaled image is `imaging.Grey[num[um]]`, and one with no
scale is `imaging.Grey[num]`.

Positions are measured from the centre of the top left pixel, with x to the
right and y down.

## From light to objects

Take off the background, smooth a little, choose a threshold, and split what
touches.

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

Measure the image the light was recorded in, and not the smoothed copy the
objects were found in.

Filters mirror the image past its edges. In a mask nothing outside the image
counts as background, so an object at the edge is not eaten from outside.

`split` cuts an object at a neck. `depth` is how much wider than the neck each
side has to be, on the half width. Raise it when rough outlines come apart into
too many pieces.

## Check by eye

`picture` stretches an image for the screen and leaves its values alone.
`overlay` draws the outline and number of each object, and `save` writes a PNG.

```monty
use "imaging"

fn check(g: imaging.Grey[num], objects: imaging.Labels[num], path: str) {
  objects.overlay(g.picture()).save(path)
}
```

A filter on the table goes back to the picture through the labels, as in
`objects.keep(table.label)`.

## How sure is the count

A count from a threshold depends on the threshold. `sweep` shows by how much. A
count to trust stays level over a wide range.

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

`count_above` takes a threshold you are not sure of, as a distribution, and gives
a count that is one too. An `if` on it then has to say how sure it wants to be.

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

That doubt is only about the threshold. A second plate would also differ by
chance, which `stats` covers. Neither function splits objects that touch. To
include that, ask at each threshold with
`limits.map(fn(t: num) => g.above(t).split().count)`.

## Lanes and lines

`down` averages across a lane and gives the profile along it. `bands` finds the
bands in a profile and the light in each, above a straight line between its ends.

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

For dark bands on a light gel, turn the image over first with
`g.linear(-1, 65535)`. `across` gives the profile that shows where the lanes are,
and `profile` follows a line at any angle.

`bands` and `peaks` work on a table or a list, which no package owns, so they are
called by name and not as methods.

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

`manders` gives the share of each channel's light that lies where the other has
some. Any background counts as light, so take it off and pass a limit for each
channel. `demos/imaging/overlap.mt` shows what happens without that.

## Where conventions differ

| Measure | Here | Elsewhere |
|---|---|---|
| Perimeter | Crofton's formula over four directions. Right to 1% for a disc, and 5% under the four sides of a square. | scikit-image's `perimeter` follows the border. Its `perimeter_crofton` with 4 directions is this one. |
| Circularity | `4 * pi * area / perimeter ** 2`, which can pass 1 for a few pixels | ImageJ caps it at 1. |
| Orientation | Degrees from the x axis to the long axis, anticlockwise | scikit-image gives radians from the vertical axis. |
| Gradient | Value per pixel | `scipy.ndimage.sobel` is 8 times this. |
| Joining | Pixels that meet at a corner are one object, unless `diagonal: false` | `scipy.ndimage.label` does not join them by default. |
| `median` and `local_mean` | The square that reaches `radius` each way | ImageJ's use a circle. |
| Otsu | One bin for each whole number, or 65,536 bins | scikit-image uses 256 bins for numbers that are not whole. |

## What it costs

On 20 megapixels most steps take under a second on a busy laptop. `count_above`
takes about two, and a `watershed` that floods the whole image about five.

A value is a `num`, so 20 megapixels take 160 MB. `draw` calls a function for every
pixel and is for small test images.
