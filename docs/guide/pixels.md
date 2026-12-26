---
title: Pixels
summary: Extent, colours and exact comparison, with no model involved.
order: 8
---

[Media](/docs/media) is the half of an image a model answers for. This is the
other half. An image has an extent, every pixel in it has a colour, and
neither is a judgement: `find` is uncertain about what it saw, and `img[0, 0]`
is not uncertain about anything.

Nothing on this page calls a model, costs money or returns a `Dist`.

## Extent

```monty
let chart = image("examples/chart.ppm")

print(chart.width, chart.height)
```

```text
8 6
```

`width` and `height` read the file's header, which is why they are attributes.
Everything that decodes is spelled as a method.

## Reading pixels

A subscript takes two keys, `x` first and then `y`. Each key is an index or a
slice, and **an index drops that axis**.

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

It is the rule strings already follow, where `s[3]` is a character and `s[3:9]`
is a string. Either bound may be left out, so `chart[:, 0]` is a whole row.

A coordinate outside the picture stops the program, and so does a fractional
one, because a pixel at 1.5 is a question about resampling that a program
should ask out loud. Slice bounds clamp, exactly as a list's do.

## Colour

A colour has four channels, each a whole number from 0 to 255, and prints as
CSS hex.

```monty
let ink = rgb(30, 30, 46)

print(ink, ink.r, ink.g, ink.b, ink.a)
print(ink == colour("#1e1e2e"), ink.hex)
```

```text
#1e1e2e 30 30 46 255
true #1e1e2e
```

`colour` takes the `#rgb`, `#rgba`, `#rrggbb` and `#rrggbbaa` forms. There is
no colour literal because `#` opens a comment. Alpha is kept rather than
dropped, and a colour that is not opaque prints its fourth pair.

```monty
print(colour("#abc"), rgb(30, 30, 46, 128))
```

```text
#aabbcc #1e1e2e80
```

`luma` is how light a pixel is, the Rec. 709 weighted sum of the encoded
channels. It is called luma and not luminance because relative luminance
needs the sRGB transfer function undone first, which is
`chroma.luminance` on the [colour spaces](/docs/guide/colour) page.

```monty
print(round(colour("#ffffff").luma), round(colour("#8a8895").luma))
```

```text
255 137
```

## Comparing with a tolerance

Two colours compare exactly with `==`. Two renders of one chart rarely do,
because anti-aliasing, quantisation and a GPU's rounding all move a channel by
one or two, so `near` states how far apart is close enough.

```monty
print(colour("#1e1e2e") near colour("#1e1e30") within 2)
print(colour("#1e1e2e") near colour("#1e1e30") within 1)
```

```text
true
false
```

The distance is the largest difference across the four channels. Unlike
numbers, colours have no default tolerance: a float's error is a mathematical
fact and a renderer's is not, so the program states one.

```monty-error
print(colour("#1e1e2e") near colour("#1e1e30"))
```

```text
error (line 1, col 25): two colours have no default tolerance, state one
  try: near colour("#1e1e2e") within 3
```

Whole images compare the same way, which is what a golden test wants. They
must have the same extent, and every pixel must be within the tolerance.

```monty
let chart = image("examples/chart.ppm")

print(chart near chart[0:8, 0:6] within 0)
```

```text
true
```

`==` between two images is refused, because comparing two decoded files is
never what the cheapest-looking operator in the language should mean.

```monty-error
let chart = image("examples/chart.ppm")

print(chart == chart)
```

```text
error (line 3, col 13): two images do not compare with ==
  try: a near b within 0
```

A failed assertion says how many pixels differ and where the worst one is,
because two images print their filenames and a reader learns nothing from
that.

```text
assert image("shot.png") near image("golden.png") within 2
  4712 of 480000 pixels differ by more than 2
  worst at 48,151: #e9e6f3 against #1e1e2e
```

## Counting

`pixels()` materialises a view, row by row, and `tally` counts how often each
value appears, commonest first. Ties keep the order they were first seen, so
the answer is stable enough to assert on.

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

`tally` is not only for pixels. It works on any list whose elements compare by
value, which is `num`, `str`, `bool`, `dur` and `Colour`.

```monty
print(["b", "a", "b"].tally())
```

```text
[{value: "b", count: 2}, {value: "a", count: 1}]
```

## Views keep their source

A rectangular slice is a view. It does not decode, and it remembers where it
came from, so `x` and `y` give its top left in the coordinates of the file it
was cut out of. Slicing a view is relative to that view, as a slice of a
string is.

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

A model is uncertain about what it found. It is not uncertain about where, and
the pixels inside a detection are exact. That join is the thing neither layer
can do alone.

```monty
let shot = image("examples/note.png")
let found = shot.find("the sidebar")[0]

print(found.width, found.height)
print(found[0, 0] == shot[found.x, found.y])
```

A region answers `x`, `y`, `width` and `height` like any other view. What it
found and how sure it was are not open yet; `docs/proposals/spatial.md` has
the plan for those.

## Saving

`save` writes an image or a view as a PNG.

```monty
let chart = image("examples/chart.ppm")
chart[2:5, 1:4].save("/tmp/corner.png")
print(image("/tmp/corner.png") near chart[2:5, 1:4] within 0)
```

```text
true
```

[Imaging](/docs/guide/imaging) measures what is in a scientific image, with more
than 8 bits and real units.

## What it costs

`width`, `height`, `x` and `y` read a header. Indexing decodes the view once
and keeps the buffer for the rest of the run, so a loop over a band pays for
one decode. `pixels()` on a whole 4K frame builds eight million values, which
is why it is a method and why a program that wants a summary slices first.

Comparing two images walks rows as bytes and only looks at the pixels of a
row that differs, so a golden test that passes is fast and one that fails
pays for what it found.

Decoding a PNG, a JPEG or an 8-bit PPM needs nothing installed.
