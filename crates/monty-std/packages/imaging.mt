# What is in a scientific image, measured: filters, thresholds, objects,
# lanes and the overlap of two channels. No model is involved.
#
#     use "imaging"
#     let cells = imaging.open("cells.tif").scaled(0.325 as num[um])
#     let objects = cells.gaussian(0.5 as num[um]).above(cells.otsu()).split()
#     print(objects.measure(cells))
#
# An image starts with no scale, and then every length is a plain number of
# pixels. [scaled] says how big a pixel is, and from there on lengths go in and
# come out in that unit. Positions are measured from the centre of the top left
# pixel, with x to the right and y down.

## The numbers of an image, one for each pixel.
native type Plane

## True or false for each pixel.
native type Bits

## The number of the object each pixel belongs to.
native type Marks

## An image of numbers. [pixel] is the distance from one pixel to the next, so
## an image in micrometres is a `Grey[num[um]]` and one with no scale is a
## `Grey[num]`.
type Grey[U] = {
  width: num,
  height: num,
  pixel: num[U],
  plane: Plane,
}

## Which pixels are in.
type Mask[U] = {
  width: num,
  height: num,
  pixel: num[U],
  bits: Bits,
}

## Objects numbered from 1, in the order a reader meets them.
type Labels[U] = {
  width: num,
  height: num,
  count: num,
  pixel: num[U],
  marks: Marks,
}

## What a file holds.
type About = {
  width: num,
  height: num,
  pages: num,
  channels: num,
  bits: num,
}

## The shape of one object. [left], [top], [right] and [bottom] are whole
## pixels, ready to cut the object out with `img[o.left:o.right,
## o.top:o.bottom]`. [major] and [minor] are the axes of the ellipse that is
## spread the same way. [orientation] is the angle from the x axis to the major
## axis, anticlockwise.
type Shape[U] = {
  label: num,
  area: num[U^2],
  x: num[U],
  y: num[U],
  left: num,
  top: num,
  right: num,
  bottom: num,
  perimeter: num[U],
  circularity: num,
  major: num[U],
  minor: num[U],
  eccentricity: num,
  orientation: num[deg],
  touches_edge: bool,
}

## The shape of one object and the values inside it. The total adds up its
## pixels.
type Object[U] = Shape[U] & {mean: num, total: num, max: num}

## A value some way along a line.
type Reading[U] = {
  at: num[U],
  value: num,
}

## A point of an image and the value there.
type Spot[U] = {
  x: num[U],
  y: num[U],
  value: num,
}

## A peak in a list of numbers. Everything but the value and the prominence is
## a position in the list or a number of steps along it, and [width] is taken
## at half the prominence.
type Peak = {
  at: num,
  value: num,
  prominence: num,
  width: num,
  left: num,
  right: num,
}

## A band of a gel. [height] and [amount] are above a straight line between
## its ends, and [amount] is the area under the band.
type Band[U] = {
  at: num[U],
  height: num,
  width: num[U],
  amount: num[U],
  left: num[U],
  right: num[U],
}

## One threshold and what lies above it.
type Step[U] = {
  threshold: num,
  count: num,
  area: num[U^2],
}

native fn _open(path: str, page: num, channel: num?) -> Plane needs { Fs }
native fn _stack(path: str, channel: num?) -> Plane[] needs { Fs }
native fn _about(path: str) -> About needs { Fs }
native fn _save(pages: Plane[], path: str, pixel: num?) -> nil needs { Fs }
native fn _channel(from: Image, name: str) -> Plane
native fn _from_rows(rows: num[][]) -> Plane
native fn _blank(width: num, height: num, value: num) -> Plane
native fn _draw(width: num, height: num, f: fn(num, num) -> num) -> Plane
native fn _ellipse(g: Plane, x: num, y: num, across: num, down: num, turn: num, value: num) -> Plane
native fn _noise(g: Plane, sd: num) -> Plane needs { Random }
native fn _shot_noise(g: Plane) -> Plane needs { Random }
native fn _size(g: Plane) -> (num, num)
native fn _at(g: Plane, x: num, y: num) -> num
native fn _values(g: Plane) -> num[]
native fn _summary(g: Plane) -> {min: num, max: num, mean: num, sd: num, total: num}
native fn _crop(g: Plane, x: num, y: num, width: num, height: num) -> Plane
native fn _pair(a: Plane, b: Plane, how: str) -> Plane
native fn _linear(g: Plane, times: num, plus: num) -> Plane
native fn _clamp(g: Plane, low: num, high: num) -> Plane
native fn _gaussian(g: Plane, sigma: num) -> Plane
native fn _gradient(g: Plane, sigma: num) -> Plane
native fn _laplacian(g: Plane, sigma: num) -> Plane
native fn _median(g: Plane, radius: num) -> Plane
native fn _mean(g: Plane, radius: num) -> Plane
native fn _opening(g: Plane, radius: num) -> Plane
native fn _otsu(g: Plane) -> num
native fn _li(g: Plane) -> num
native fn _above(g: Plane, limit: num) -> Bits
native fn _below(g: Plane, limit: num) -> Bits
native fn _above_local(g: Plane, radius: num, offset: num, k: num) -> Bits
native fn _sweep[N: nums](g: Plane, limits: N, least: num) -> {count: num[], pixels: num[]}
native fn _listed[N: nums](values: N) -> num[]
native fn _count(g: Plane, limit: Dist[num], least: num) -> Dist[num]
native fn _maxima(g: Plane, apart: num, above: num) -> {x: num[], y: num[], value: num[]}
native fn _distance(m: Bits, pixel: num) -> Plane
native fn _morph(m: Bits, radius: num, shape: str, how: str) -> Bits
native fn _element(m: Bits, element: num[][], grow: bool) -> Bits
native fn _combine(a: Bits, b: Bits, how: str) -> Bits
native fn _inverse(m: Bits) -> Bits
native fn _set(m: Bits) -> num
native fn _bits_size(m: Bits) -> (num, num)
native fn _is_set(m: Bits, x: num, y: num) -> bool
native fn _fill_holes(m: Bits, most: num?) -> Bits
native fn _label(m: Bits, diagonal: bool) -> Marks
native fn _split(m: Bits, depth: num) -> Marks
native fn _watershed(surface: Plane, seeds: Marks, inside: Bits?) -> Marks
native fn _count_marks(l: Marks) -> num
native fn _keep[N: nums](l: Marks, labels: N) -> Marks
native fn _marked(l: Marks) -> Bits
native fn _mark_at(l: Marks, x: num, y: num) -> num
native fn _seeds(width: num, height: num, x: num[], y: num[]) -> Marks
native fn _measure(l: Marks, g: Plane?) -> {label: num[], area: num[], x: num[], y: num[], left: num[], top: num[], right: num[], bottom: num[], perimeter: num[], circularity: num[], major: num[], minor: num[], eccentricity: num[], orientation: num[], total: num[], max: num[], touches_edge: bool[]}
native fn _picture(g: Plane, low: num?, high: num?, clip: num) -> Image
native fn _composite(red: Plane?, green: Plane?, blue: Plane?, clip: num) -> Image
native fn _bits_picture(m: Bits) -> Image
native fn _overlay(l: Marks, on: Image, numbers: bool) -> Image
native fn _profile(g: Plane, x0: num, y0: num, x1: num, y1: num, width: num) -> {at: num[], value: num[]}
native fn _along(g: Plane, down: bool, from: num?, to: num?) -> num[]
native fn _peaks[N: nums](values: N, prominence: num, above: num?, apart: num) -> {at: num[], value: num[], prominence: num[], width: num[], left: num[], right: num[]}
native fn _bands(values: num[], prominence: num, apart: num) -> {at: num[], height: num[], width: num[], amount: num[], left: num[], right: num[]}
native fn _pearson(a: Plane, b: Plane, within: Bits?) -> num
native fn _manders(a: Plane, b: Plane, above_a: num, above_b: num, within: Bits?) -> {first: num, second: num}

fn _grey[U](plane: Plane, pixel: num[U]) -> Grey[U] {
  let size = _size(plane)
  return {width: size[0], height: size[1], pixel: pixel, plane: plane}
}

fn _mask[U](bits: Bits, pixel: num[U]) -> Mask[U] {
  let size = _bits_size(bits)
  return {width: size[0], height: size[1], pixel: pixel, bits: bits}
}

fn _labels[U](marks: Marks, like: Mask[U]) -> Labels[U] => {
  width: like.width,
  height: like.height,
  count: _count_marks(marks),
  pixel: like.pixel,
  marks: marks,
}

fn _alike[U](a: num[U], b: num[U]) {
  if not a near b {
    fail("a pixel of one image is ${a} wide and a pixel of the other is ${b}")
  }
}

fn _bits_of[U](m: Mask[U]?) -> Bits? {
  if m == missing {
    return missing
  }
  return m.bits
}

# ---- files --------------------------------------------------------------

## A greyscale PNG or TIFF of 8, 16, 32 or 64 bits, with every value as it was
## stored. [page] counts from 0 through a stack. A file with several channels
## wants the number of one of them, also from 0. In a TIFF that calls white 0
## the whole numbers are turned over, so a larger value is always lighter.
fn open(path: str, page: num = 0, channel: num? = missing) -> Grey[num] => _grey(_open(path, page, channel), 1)

## Every page of a TIFF, all in memory at once.
fn stack(path: str, channel: num? = missing) -> Grey[num][] => _stack(path, channel).map(fn(p: Plane) => _grey(p, 1))

## The size of a file's pages without reading their pixels.
fn about(path: str) -> About needs { Fs } => _about(path)

## The size of a pixel, where a TIFF says. It comes from OME-XML, from ImageJ's
## own note, or from a resolution in inches or centimetres. Some software
## writes 72 dots to the inch because it has to write something, which comes
## out as 352.8.
native fn pixel_size(path: str) -> num[um]? needs { Fs }

## Write an image as TIFF or PNG in the narrowest form that keeps every value.
## A TIFF also holds the size of a pixel, given as `micrometres: g.pixel`.
fn save[U](g: Grey[U], path: str, micrometres: num[um]? = missing) {
  _save([g.plane], path, if micrometres == missing { missing } else { micrometres as num })
}

## Write images as the pages of one TIFF.
fn save_stack[U](pages: Grey[U][], path: str, micrometres: num[um]? = missing) {
  _save(pages.map(fn(g: Grey[U]) => g.plane), path, if micrometres == missing { missing } else { micrometres as num })
}

## One channel of an image, from 0 to 255.
fn channel(img: Image, name: str in ["red", "green", "blue", "alpha"]) -> Grey[num] => _grey(_channel(img, name), 1)

## How light each pixel of an image is, as `Colour.luma` has it.
fn luma(img: Image) -> Grey[num] => _grey(_channel(img, "luma"), 1)

# ---- made images --------------------------------------------------------

## An image from its rows.
fn from_rows(rows: num[][]) -> Grey[num] => _grey(_from_rows(rows), 1)

## An image of one value throughout.
fn blank(width: num, height: num, value: num = 0) -> Grey[num] => _grey(_blank(width, height, value), 1)

## An image worked out from the column and row of each pixel, to test an
## analysis on something whose answer is known.
fn draw(width: num, height: num, f: fn(num, num) -> num) -> Grey[num] => _grey(_draw(width, height, f), 1)

## The image with an ellipse painted on it. [turn] is anticlockwise.
fn ellipse[U](g: Grey[U], x: num[U], y: num[U], across: num[U], down: num[U], value: num, turn: num[deg] = 0) -> Grey[U] {
  let px = g.pixel
  return _grey(_ellipse(g.plane, x / px, y / px, across / px, down / px, turn as num, value), px)
}

## The image with a disc painted on it.
fn disc[U](g: Grey[U], x: num[U], y: num[U], radius: num[U], value: num) -> Grey[U] => ellipse(g, x, y, radius, radius, value)

## The image with noise from a normal distribution, as a camera's reading has.
fn noise[U](g: Grey[U], sd: num) -> Grey[U] => _grey(_noise(g.plane, sd), g.pixel)

## Counts of photons when each value is the mean number that arrive.
fn shot_noise[U](g: Grey[U]) -> Grey[U] => _grey(_shot_noise(g.plane), g.pixel)

# ---- values -------------------------------------------------------------

## Say how big a pixel is. The unit comes with it, and lengths are then
## measured in that unit.
##
##     let cells = imaging.open("cells.tif").scaled(0.325 as num[um])
fn scaled[U](g: Grey[num], pixel: num[U]) -> Grey[U] {
  if not pixel > 0 {
    fail("a pixel has a size above 0, and this is ${pixel}")
  }
  return _grey(g.plane, pixel)
}

## The value of the pixel at a column and row.
fn at[U](g: Grey[U], x: num, y: num) -> num => _at(g.plane, x, y)

## Every value, row by row from the top.
fn values[U](g: Grey[U]) -> num[] => _values(g.plane)

## The least and greatest value, the mean, the standard deviation and the sum.
fn summary[U](g: Grey[U]) -> {min: num, max: num, mean: num, sd: num, total: num} => _summary(g.plane)

## Part of an image, in whole pixels.
fn crop[U](g: Grey[U], x: num, y: num, width: num, height: num) -> Grey[U] => _grey(_crop(g.plane, x, y, width, height), g.pixel)

fn _both[U](a: Grey[U], b: Grey[U], how: str) -> Grey[U] {
  _alike(a.pixel, b.pixel)
  return _grey(_pair(a.plane, b.plane, how), a.pixel)
}

## The sum of two images, pixel by pixel.
fn add[U](a: Grey[U], b: Grey[U]) -> Grey[U] => _both(a, b, "add")

## The first image less the second. Values may go below 0.
fn subtract[U](a: Grey[U], b: Grey[U]) -> Grey[U] => _both(a, b, "subtract")

## The product of two images, pixel by pixel.
fn multiply[U](a: Grey[U], b: Grey[U]) -> Grey[U] => _both(a, b, "multiply")

## The first image over the second, as for a flat field.
fn divide[U](a: Grey[U], b: Grey[U]) -> Grey[U] => _both(a, b, "divide")

## Every value times a number, plus another. `g.linear(-1, 255)` turns an
## 8-bit image over.
fn linear[U](g: Grey[U], times: num, plus: num = 0) -> Grey[U] => _grey(_linear(g.plane, times, plus), g.pixel)

## Values outside the limits moved to the nearer one.
fn clamped[U](g: Grey[U], low: num, high: num) -> Grey[U] => _grey(_clamp(g.plane, low, high), g.pixel)

## The greatest value of each pixel through a stack, or the mean.
fn project[U](pages: Grey[U][], by: "max" or "mean" = "max") -> Grey[U] {
  if len(pages) == 0 {
    fail("there are no pages to project")
  }
  let out = pages[0]
  for g in pages.drop(1) {
    out = _both(out, g, if by == "max" { "max" } else { "add" })
  }
  return if by == "max" { out } else { linear(out, 1 / len(pages)) }
}

# ---- filters ------------------------------------------------------------

## The image blurred by a Gaussian of standard deviation [sigma], cut off at 4
## of them. Every filter mirrors the image past its edges.
fn gaussian[U](g: Grey[U], sigma: num[U]) -> Grey[U] => _grey(_gaussian(g.plane, sigma / g.pixel), g.pixel)

## The median of the square that reaches [radius] each way. It takes out specks
## and keeps edges.
fn median[U](g: Grey[U], radius: num[U]) -> Grey[U] => _grey(_median(g.plane, radius / g.pixel), g.pixel)

## The mean of the square that reaches [radius] each way.
fn local_mean[U](g: Grey[U], radius: num[U]) -> Grey[U] => _grey(_mean(g.plane, radius / g.pixel), g.pixel)

## How steep the image is, in value per pixel. Without [sigma] it is Sobel's
## operator, scaled so that a ramp climbing 1 a pixel gives 1. With it, the
## slope is that of the blurred image.
fn gradient[U](g: Grey[U], sigma: num[U] = 0) -> Grey[U] => _grey(_gradient(g.plane, sigma / g.pixel), g.pixel)

## The Laplacian of the blurred image, per pixel squared. A bright spot of
## radius r gives its lowest value where [sigma] is r / sqrt(2).
fn laplacian[U](g: Grey[U], sigma: num[U]) -> Grey[U] => _grey(_laplacian(g.plane, sigma / g.pixel), g.pixel)

## The light behind the objects, to [subtract]. [radius] has to be larger than
## that of any object. "opening" keeps only what a disc of that radius fits
## under, so noise pulls it low, and a little blur first helps. "median" is not
## moved by noise, and wants the background to fill more than half of every
## window.
fn background[U](g: Grey[U], radius: num[U], by: "opening" or "median" = "opening") -> Grey[U] {
  let r = radius / g.pixel
  return _grey(if by == "median" { _median(g.plane, r) } else { _opening(g.plane, r) }, g.pixel)
}

# ---- thresholds ---------------------------------------------------------

## The threshold that leaves the least variance on each side of it. A value of
## the image, and [above] it is the brighter class. Otsu 1979.
fn otsu[U](g: Grey[U]) -> num => _otsu(g.plane)

## The threshold of least cross entropy, which finds faint objects that Otsu's
## misses when they cover little of the image. Li and Tam 1998.
fn li[U](g: Grey[U]) -> num => _li(g.plane)

## The pixels above a value.
fn above[U](g: Grey[U], limit: num) -> Mask[U] => _mask(_above(g.plane, limit), g.pixel)

## The pixels below a value.
fn below[U](g: Grey[U], limit: num) -> Mask[U] => _mask(_below(g.plane, limit), g.pixel)

## The pixels above the mean of the square around them, plus [k] standard
## deviations of that square, plus [offset]. For light that is uneven across
## the image.
fn above_local[U](g: Grey[U], radius: num[U], offset: num = 0, k: num = 0) -> Mask[U] => _mask(_above_local(g.plane, radius / g.pixel, offset, k), g.pixel)

# ---- masks --------------------------------------------------------------

## Whether the pixel at a column and row is in.
fn is_set[U](m: Mask[U], x: num, y: num) -> bool => _is_set(m.bits, x, y)

## The area that is in.
fn covered[U](m: Mask[U]) -> num[U^2] => _set(m.bits) * m.pixel * m.pixel

## The share of the image that is in, from 0 to 1.
fn share[U](m: Mask[U]) -> num => _set(m.bits) / (m.width * m.height)

fn _joined[U](a: Mask[U], b: Mask[U], how: str) -> Mask[U] {
  _alike(a.pixel, b.pixel)
  return _mask(_combine(a.bits, b.bits, how), a.pixel)
}

## Pixels in both masks.
fn both[U](a: Mask[U], b: Mask[U]) -> Mask[U] => _joined(a, b, "both")

## Pixels in either mask.
fn either[U](a: Mask[U], b: Mask[U]) -> Mask[U] => _joined(a, b, "either")

## Pixels in the first mask and not in the second.
fn without[U](a: Mask[U], b: Mask[U]) -> Mask[U] => _joined(a, b, "without")

## The pixels that are out.
fn inverse[U](m: Mask[U]) -> Mask[U] => _mask(_inverse(m.bits), m.pixel)

fn _shaped[U](m: Mask[U], radius: num[U], shape: str, how: str) -> Mask[U] => _mask(_morph(m.bits, radius / m.pixel, shape, how), m.pixel)

## Take off every pixel within [radius] of one that is out. A disc reaches a
## pixel whose centre is that far away. Nothing outside the image counts, here
## and in the three below.
fn erode[U](m: Mask[U], radius: num[U], shape: "disc" or "square" or "diamond" = "disc") -> Mask[U] => _shaped(m, radius, shape, "erode")

## Add every pixel within [radius] of one that is in.
fn dilate[U](m: Mask[U], radius: num[U], shape: "disc" or "square" or "diamond" = "disc") -> Mask[U] => _shaped(m, radius, shape, "dilate")

## Erode and then dilate, which removes specks and thin bridges.
fn opening[U](m: Mask[U], radius: num[U], shape: "disc" or "square" or "diamond" = "disc") -> Mask[U] => _shaped(m, radius, shape, "opening")

## Dilate and then erode, which closes narrow gaps.
fn closing[U](m: Mask[U], radius: num[U], shape: "disc" or "square" or "diamond" = "disc") -> Mask[U] => _shaped(m, radius, shape, "closing")

## Erode with an element of your own, as rows of 0 and 1 around a middle pixel.
fn erode_with[U](m: Mask[U], element: num[][]) -> Mask[U] => _mask(_element(m.bits, element, false), m.pixel)

## Dilate with an element of your own.
fn dilate_with[U](m: Mask[U], element: num[][]) -> Mask[U] => _mask(_element(m.bits, element, true), m.pixel)

## Fill what is shut in by the mask, or only the holes of at most an area.
fn fill_holes[U](m: Mask[U], most: num[U^2]? = missing) -> Mask[U] {
  let limit = if most == missing { missing } else { most / (m.pixel * m.pixel) }
  return _mask(_fill_holes(m.bits, limit), m.pixel)
}

## How far each pixel is from the nearest one that is out, centre to centre,
## in the unit of the image.
fn distance[U](m: Mask[U]) -> Grey[U] => _grey(_distance(m.bits, m.pixel as num), m.pixel)

# ---- objects ------------------------------------------------------------

## Number the separate objects. Pixels that meet at a corner are joined unless
## [diagonal] is false.
fn label[U](m: Mask[U], diagonal: bool = true) -> Labels[U] => _labels(_label(m.bits, diagonal), m)

## Number the objects, and cut apart those that touch. An object is cut at a
## neck when each side is wider than it, by more than [depth] on the half
## width. The default is three quarters of a pixel. Raise it when rough
## outlines are cut into too many pieces.
fn split[U](m: Mask[U], depth: num[U]? = missing) -> Labels[U] => _labels(_split(m.bits, if depth == missing { 0.75 } else { depth / m.pixel }), m)

## Local peaks above a value, none within [apart] of a higher one.
fn maxima[U](g: Grey[U], apart: num[U], above: num) -> Table[Spot[U]] {
  let found = _maxima(g.plane, apart / g.pixel, above)
  return Table({
    x: Column(found.x) * g.pixel,
    y: Column(found.y) * g.pixel,
    value: Column(found.value),
  })
}

## A seed for [watershed] at each spot, numbered in the order given.
fn seeds[U](g: Grey[U], spots: Table[Spot[U]]) -> Labels[U] {
  let marks = _seeds(g.width, g.height, (spots.x / g.pixel).list(), (spots.y / g.pixel).list())
  return _labels(marks, _mask(_marked(marks), g.pixel))
}

## Flood a surface from its seeds, lowest first, until the floods meet. With
## [within] they stay inside a mask. For bright objects flood the image turned
## over, `g.linear(-1)`.
fn watershed[U](surface: Grey[U], from: Labels[U], within: Mask[U]? = missing) -> Labels[U] => {...from, marks: _watershed(surface.plane, from.marks, _bits_of(within))}

## The pixels that belong to any object.
fn mask[U](l: Labels[U]) -> Mask[U] => _mask(_marked(l.marks), l.pixel)

## The number of the object at a column and row, or 0.
fn label_at[U](l: Labels[U], x: num, y: num) -> num => _mark_at(l.marks, x, y)

## Only the objects whose numbers are listed, which keep their numbers. With
## [measure], `objects.keep(table.label)` draws what a filter let through.
fn keep[U, N: nums](l: Labels[U], labels: N) -> Labels[U] {
  let marks = _keep(l.marks, labels)
  return {...l, marks: marks, count: _count_marks(marks)}
}

## Without the objects cut off by the edge of the image.
fn without_edge[U](l: Labels[U]) -> Labels[U] => keep(l, shapes(l).filter(fn(o) => not o.touches_edge).label)

## Without the objects under an area.
fn without_small[U](l: Labels[U], least: num[U^2]) -> Labels[U] => keep(l, shapes(l).filter(fn(o) => o.area >= least).label)

## The shape of every object. The perimeter is Crofton's, from lines in four
## directions, which is right on average over every direction and gives a
## square 5% less than its four sides. The circularity is 4 pi area over the
## perimeter squared, 1 for a disc. A few pixels can come out above 1.
fn shapes[U](l: Labels[U]) -> Table[Shape[U]] {
  let m = _measure(l.marks, missing)
  let px = l.pixel
  return Table({
    label: Column(m.label),
    area: Column(m.area) * (px * px),
    x: Column(m.x) * px,
    y: Column(m.y) * px,
    left: Column(m.left),
    top: Column(m.top),
    right: Column(m.right),
    bottom: Column(m.bottom),
    perimeter: Column(m.perimeter) * px,
    circularity: Column(m.circularity),
    major: Column(m.major) * px,
    minor: Column(m.minor) * px,
    eccentricity: Column(m.eccentricity),
    orientation: Column(m.orientation) as Column[num[deg]],
    touches_edge: Column(m.touches_edge),
  })
}

## The shape of every object and the values of an image inside it. Pass the
## image the values should come from, which is often not the filtered one the
## objects were found in.
fn measure[U](l: Labels[U], g: Grey[U]) -> Table[Object[U]] {
  _alike(l.pixel, g.pixel)
  let m = _measure(l.marks, g.plane)
  let total = Column(m.total)
  return shapes(l).with(mean: total / Column(m.area), total: total, max: Column(m.max))
}

# ---- looking ------------------------------------------------------------

## An image to look at, with [low] drawn black and [high] white. Left out, they
## clip a share of the pixels, half at each end. The values to measure stay
## where they were.
fn picture[U](g: Grey[U], low: num? = missing, high: num? = missing, clip: num = 0.0035) -> Image => _picture(g.plane, low, high, clip)

## A mask to look at, white where it is in.
fn mask_picture[U](m: Mask[U]) -> Image => _bits_picture(m.bits)

## Channels to look at together, each stretched by itself.
fn composite[U](red: Grey[U]? = missing, green: Grey[U]? = missing, blue: Grey[U]? = missing, clip: num = 0.0035) -> Image {
  let plane = fn(g: Grey[U]?) -> Plane? {
    if g == missing {
      return missing
    }
    return g.plane
  }
  return _composite(plane(red), plane(green), plane(blue), clip)
}

## The outline and number of every object, drawn on an image to check by eye.
##
##     objects.overlay(cells.picture()).save("check.png")
fn overlay[U](l: Labels[U], on: Image, numbers: bool = true) -> Image => _overlay(l.marks, on, numbers)

# ---- lines and lanes ----------------------------------------------------

## Values along a line, about a pixel apart. A line with a width gives the
## mean across it.
fn profile[U](g: Grey[U], x0: num[U], y0: num[U], x1: num[U], y1: num[U], width: num[U] = 0) -> Table[Reading[U]] {
  let px = g.pixel
  let found = _profile(g.plane, x0 / px, y0 / px, x1 / px, y1 / px, width / px)
  return Table({at: Column(found.at) * px, value: Column(found.value)})
}

fn _readings[U](values: num[], pixel: num[U]) -> Table[Reading[U]] => Table({at: Column(range(len(values))) * pixel, value: Column(values)})

fn _pixels[U](length: num[U]?, pixel: num[U]) -> num? {
  if length == missing {
    return missing
  }
  return length / pixel
}

## The mean of each row between two columns, from the top down, which is the
## profile of a gel's lane.
fn down[U](g: Grey[U], from: num[U]? = missing, to: num[U]? = missing) -> Table[Reading[U]] => _readings(_along(g.plane, true, _pixels(from, g.pixel), _pixels(to, g.pixel)), g.pixel)

## The mean of each column between two rows, from left to right, which shows
## where the lanes are.
fn across[U](g: Grey[U], from: num[U]? = missing, to: num[U]? = missing) -> Table[Reading[U]] => _readings(_along(g.plane, false, _pixels(from, g.pixel), _pixels(to, g.pixel)), g.pixel)

## The peaks in a list or column of numbers. The prominence is how far a peak
## stands above the higher of the two lowest points between it and anything
## taller. [apart] is the least number of steps between two peaks.
fn peaks[N: nums](values: N, prominence: num = 0, above: num? = missing, apart: num = 1) -> Table[Peak] {
  let p = _peaks(values, prominence, above, apart)
  return Table({
    at: Column(p.at),
    value: Column(p.value),
    prominence: Column(p.prominence),
    width: Column(p.width),
    left: Column(p.left),
    right: Column(p.right),
  })
}

## The bands of a profile, brighter than what is around them. A band runs to
## the lowest point between it and its neighbour, or one and a half widths, and
## the background is a straight line between its ends. For dark bands on a
## light gel, turn the image over with [linear] first.
fn bands[U](p: Table[Reading[U]], prominence: num, apart: num[U] = 0) -> Table[Band[U]] {
  if len(p) < 3 {
    fail("bands need a profile of at least 3 readings, and this has ${len(p)}")
  }
  let step = (p.at[-1] - p.at[0]) / (len(p) - 1)
  let b = _bands(p.value.list(), prominence, apart / step)
  let start = p.at[0]
  return Table({
    at: Column(b.at) * step + start,
    height: Column(b.height),
    width: Column(b.width) * step,
    amount: Column(b.amount) * step,
    left: Column(b.left) * step + start,
    right: Column(b.right) * step + start,
  })
}

# ---- two channels -------------------------------------------------------

## The correlation between two channels, pixel by pixel. Background that both
## share raises it, so give the mask of what matters.
fn pearson[U](a: Grey[U], b: Grey[U], within: Mask[U]? = missing) -> num => _pearson(a.plane, b.plane, _bits_of(within))

## The share of each channel's intensity that lies where the other is above its
## limit, first a's and then b's. The limits matter, so take the
## background off and choose them on purpose. Manders 1993.
fn manders[U](a: Grey[U], b: Grey[U], above_a: num = 0, above_b: num = 0, within: Mask[U]? = missing) -> {first: num, second: num} => _manders(a.plane, b.plane, above_a, above_b, _bits_of(within))

# ---- how sure a count is ------------------------------------------------

fn _least[U](area: num[U^2], pixel: num[U]) -> num => area / (pixel * pixel)

## How many objects of at least an area lie above each threshold, and how much
## they and everything else above it cover. A count to trust stays level over a
## wide range. Objects that touch count once, since nothing here splits them.
fn sweep[U, N: nums](g: Grey[U], thresholds: N, least: num[U^2] = 0) -> Table[Step[U]] {
  let found = _sweep(g.plane, thresholds, _least(least, g.pixel))
  let limits = _listed(thresholds)
  return Table({
    threshold: Column(limits),
    count: Column(found.count),
    area: Column(found.pixels) * (g.pixel * g.pixel),
  })
}

## The count that goes with a threshold you are not sure of. Say how sure as a
## distribution, such as `g.otsu() * (0.8 to 1.25)`. What comes back is a
## distribution too, and it carries only the doubt in the threshold.
fn count_above[U](g: Grey[U], threshold: Dist[num], least: num[U^2] = 0) -> Dist[num] => _count(g.plane, threshold, _least(least, g.pixel))

# ---- tests --------------------------------------------------------------

fn _two() -> Grey[num] => blank(60, 40).disc(15, 20, 8, 100).disc(42, 20, 5, 50)

test "objects are found and measured" {
  let g = _two()
  let found = g.above(g.li()).label().measure(g)
  assert len(found) == 2
  assert found[0].x near 15
  assert found[1].y near 20
  assert found.area[0] near 201 within 6
  assert found.total[1] == 50 * found.area[1]
  assert found.max.list() == [100, 50]
  assert not found.touches_edge.any()
}

test "a scale turns every length into its unit" {
  let raw = _two()
  let g = raw.scaled(0.5 as num[um])
  let found = g.above(10).label().shapes()
  let area: num[um^2] = found[0].area
  let x: num[um] = found[0].x
  assert area as num near raw.above(10).label().shapes()[0].area / 4
  assert x as num near 7.5
  assert g.gaussian(1 as num[um]).values() == raw.gaussian(2).values()
  assert g.above(10).covered() as num near raw.above(10).covered() / 4
}

test "two scales do not mix" {
  let a = _two().scaled(0.5 as num[um])
  let b = _two().scaled(0.25 as num[um])
  assert fails {
    a.add(b)
  }
}

test "arithmetic on images" {
  let a = from_rows([[1, 2], [3, 4]])
  let b = from_rows([[4, 3], [2, 1]])
  assert a.add(b).values() == [5, 5, 5, 5]
  assert a.subtract(b).values() == [-3, -1, 1, 3]
  assert a.divide(b).values() == [0.25, 2 / 3, 1.5, 4]
  assert a.linear(-1, 5).values() == b.values()
  assert project([a, b]).values() == [4, 3, 3, 4]
  assert project([a, b], by: "mean").values() == [2.5, 2.5, 2.5, 2.5]
  assert a.at(1, 0) == 2
  assert a.crop(1, 0, 1, 2).values() == [2, 4]
  assert a.clamped(2, 3).values() == [2, 2, 3, 3]
  assert a.summary().mean == 2.5
}

test "a stretched picture leaves the numbers alone" {
  let g = draw(64, 4, fn(x: num, y: num) => 1000 + x)
  let shown = g.picture(low: 1000, high: 1063)
  assert shown[0, 0] == rgb(0, 0, 0)
  assert shown[63, 0] == rgb(255, 255, 255)
  assert g.at(63, 0) == 1063
  assert luma(shown).at(63, 0) near 255
  assert channel(shown, "red").at(0, 0) == 0
}

test "masks combine" {
  let a = from_rows([[1, 1, 0, 0]]).above(0)
  let b = from_rows([[0, 1, 1, 0]]).above(0)
  assert a.both(b).covered() == 1
  assert a.either(b).covered() == 3
  assert a.without(b).is_set(0, 0)
  assert a.inverse().share() == 0.5
}

test "shapes grow, shrink and fill" {
  let ring = blank(30, 30).disc(15, 15, 10, 1).disc(15, 15, 4, 0).above(0)
  let solid = ring.fill_holes()
  assert solid.covered() - ring.covered() == 49
  assert ring.fill_holes(most: 48).covered() == ring.covered()
  assert ring.fill_holes(most: 49).covered() == solid.covered()
  assert solid.erode(3).covered() < solid.covered()
  assert solid.distance().at(15, 15) near 10 within 1
  assert solid.opening(2, shape: "square").both(solid).covered() == solid.opening(2, shape: "square").covered()
  assert ring.closing(5).covered() >= solid.covered()
  let cross = [[0, 1, 0], [1, 1, 1], [0, 1, 0]]
  assert solid.dilate_with(cross).covered() == solid.dilate(1).covered()
  assert solid.erode_with(cross).covered() == solid.erode(1).covered()
}

test "touching cells come apart, and what a filter drops is dropped" {
  let g = blank(120, 60).disc(30, 30, 15, 200).disc(54, 30, 15, 200).disc(100, 30, 3, 200).disc(119, 5, 6, 200)
  assert g.above(0).label().count == 3
  let cells = g.above(0).split()
  assert cells.count == 4
  assert cells.without_edge().count == 3
  assert cells.without_small(100).count == 2
  let large = cells.measure(g).filter(fn(o) => o.area > 100)
  let kept = cells.keep(large.label)
  assert kept.shapes().label.list() == large.label.list()
  assert kept.label_at(30, 30) == cells.label_at(30, 30)
  assert kept.label_at(100, 30) == 0
}

test "a watershed from chosen seeds" {
  let g = blank(80, 40).disc(25, 20, 12, 1).disc(50, 20, 15, 1)
  let inside = g.above(0)
  let depth = inside.distance()
  let spots = depth.maxima(8, 5)
  assert len(spots) == 2
  let cells = depth.linear(-1).watershed(depth.seeds(spots), within: inside)
  assert cells.count == 2
  assert cells.mask().covered() == inside.covered()
}

test "background under uneven light" {
  let light = draw(100, 60, fn(x: num, y: num) => 200 + x)
  let g = light.disc(30, 30, 5, 500).disc(70, 30, 5, 500)
  for by in ["opening", "median"] {
    let left = if by == "median" { g.background(12, by: "median") } else { g.background(12) }
    let flat = g.subtract(left)
    assert flat.at(50, 30) near 0 within 12
    assert flat.above(100).label().count == 2
  }
}

test "a line across a disc" {
  let line = _two().scaled(2 as num[um]).profile(0, 40 as num[um], 100 as num[um], 40 as num[um])
  assert len(line) == 51
  assert line.value.max() == 100
  let half: num[um] = 50
  assert line.at[-1] == half * 2
}

test "lanes and bands" {
  let gel = draw(60, 100, fn(x: num, y: num) => if x > 20 and x < 40 { 100 / (1 + (y - 30) ** 2) + 50 / (1 + (y - 70) ** 2) } else { 0 })
  let lanes = peaks(gel.across().value, prominence: 1)
  assert len(lanes) == 1
  let found = bands(gel.down(from: 25, to: 35), prominence: 5)
  assert found.at[0] near 30 within 0.1
  assert found.at[1] near 70 within 0.1
  assert found.amount[0] / found.amount[1] near 2 within 0.1
}

test "peaks have a prominence" {
  let p = peaks([0, 3, 1, 5, 0, 2, 0], prominence: 2)
  assert p.at.list() == [1, 3, 5]
  assert p.prominence.list() == [2, 5, 2]
  assert peaks(Column([0, 3, 1, 5, 0, 2, 0]), above: 2.5).value.list() == [3, 5]
}

test "two channels" {
  let a = blank(40, 20).disc(10, 10, 5, 10)
  let b = blank(40, 20).disc(10, 10, 5, 7).disc(30, 10, 5, 7)
  let m = manders(a, b)
  assert m.first == 1
  assert m.second == 0.5
  assert pearson(a, a.linear(-2, 5)) near -1
  assert composite(red: a, green: b)[10, 10] == rgb(255, 255, 0)
}

test "a count is as sure as its threshold" {
  let g = blank(60, 20).disc(10, 10, 4, 100).disc(30, 10, 4, 60).disc(50, 10, 4, 30)
  let steps = g.sweep([20, 50, 80, 120])
  assert steps.count.list() == [3, 2, 1, 0]
  let n = g.count_above(40 to 70)
  assert (n == 1 or n == 2) @ 0.9
  assert p(n == 2) > 0.5
  assert (g.count_above(uniform(35, 55)) == 2) @ 0.99
}

test "noise is noise" {
  let g = blank(100, 100, value: 50)
  assert g.noise(3).summary().sd near 3 within 0.2
  assert g.shot_noise().summary().sd near 50 ** 0.5 within 0.4
}

test "files" {
  let path = "/tmp/monty-imaging-test.tif"
  let g = _two().scaled(0.25 as num[um])
  g.save(path, micrometres: g.pixel)
  assert open(path).values() == g.values()
  assert pixel_size(path) == g.pixel
  save_stack([_two(), _two().linear(2)], path)
  assert about(path) == {width: 60, height: 40, pages: 2, channels: 1, bits: 8}
  assert stack(path)[1].values() == open(path, page: 1).values()
  assert pixel_size(path) == missing
  let png = "/tmp/monty-imaging-test.png"
  g.above(10).label().overlay(g.picture()).save(png)
  assert image(png).width == 60
}

test "what cannot be done is refused" for bad in [
  fn() { from_rows([[1, 2], [3]]) },
  fn() { blank(0, 5) },
  fn() { blank(1e9, 1e9) },
  fn() { blank(5, 5).otsu() },
  fn() { blank(5, 5).at(5, 0) },
  fn() { blank(5, 5).gaussian(-1) },
  fn() { blank(5, 5).median(1000) },
  fn() { blank(5, 5).crop(3, 3, 5, 5) },
  fn() { blank(5, 5).add(blank(6, 5)) },
  fn() { blank(5, 5, value: 1).divide(blank(5, 5)) },
  fn() { blank(5, 5).scaled(0) },
  fn() { blank(5, 5, value: 1).above(0).distance() },
  fn() { blank(5, 5).above(0).label().keep([1]) },
  fn() { blank(5, 5).linear(1e308, 0).linear(1e308).add(blank(5, 5, value: 1e308).linear(10)) },
  fn() { blank(5, 5).save("a.gif") },
  fn() { blank(5, 5, value: 0.5).save("/tmp/monty-imaging-test.png") },
  fn() { blank(5, 5).picture().save("a.jpg") },
  fn() { peaks([1, 2, 1], prominence: -1) },
] {
  assert fails {
    bad()
  }
}
