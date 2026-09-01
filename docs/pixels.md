# Pixels, the exact layer

> Design note. Implemented.

> `find` says what is in a picture. Nothing in monty says what the picture
> is. A language that can only ask a model about an image is not
> media-native, it is model-native.

The essay this language comes from argues by analogy with text. Strings
became first class when languages gave them both halves: `s.contains("cat")`
and `s[3]`. monty had the first half for images and nothing of the second.
`find`, `count`, `text`, `ask` and `~` all reach for a model, all cost money
and time, and all answer in judgements. An `Image` could not say how wide it
was.

The absence showed up the first time a program checked its own output. A
renderer writes a chart, a screenshot comes back from a browser, a plot goes
to a file, and the question is whether the left edge is straight and the band
is one colour. That question has an exact answer sitting in the file, and
reaching it used to mean leaving monty.

The guide page [pixels](guide/pixels.md) is the tutorial. This note is the
argument, and it records the decisions a reader will otherwise have to
reconstruct from the code.

## The workload

Reading a rendered chart, in Python, as it had to be written:

```python
f = open('chart.ppm', 'rb'); assert f.readline().strip() == b'P6'
line = f.readline()
while line.startswith(b'#'): line = f.readline()
w, h = map(int, line.split()); f.readline()
data = f.read()
def px(x, y):
    i = (y * w + x) * 3
    return (data[i], data[i+1], data[i+2])

c = Counter(px(x, y) for x in range(48, 57) for y in range(100, 600))
for col, n in c.most_common(8): print('   ', col, n)

for y in range(150, 190):
    row = ''.join('%3d' % (sum(px(x, y)) // 3) for x in range(46, 59))
    print('y=%3d %s' % (y, row))
```

Thirteen lines, eight of them a header parser and a pixel accessor, and the
program reads exactly one uncompressed format. The same work in monty:

```monty
let chart = image("examples/chart.ppm")

for {value, count} in chart.pixels().tally() {
  print(" ", value, count)
}

for y in range(0, chart.height) {
  let row = chart[0:8, y].map(fn(c: Colour) -> str { return str(round(c.luma)).pad_start(4) })
  print(f"y={y}", row.join(""))
}
```

```text
  #e9e6f3 21
  #1e1e2e 21
  #8a8895 6
y=0  232 137  31  31  31  31  31  31
y=1  232 232 137  31  31  31  31  31
y=2  232 232 232 137  31  31  31  31
y=3  232 232 232 232 137  31  31  31
y=4  232 232 232 232 232 137  31  31
y=5  232 232 232 232 232 232 137  31
```

That is `tests/golden/pixels.mt` against an eight by six fixture, and the
staircase in the luma map is the anti-aliased edge the Python was squinting
at. `#8a8895` is the blend, and finding it is the whole job.

Seven lines against thirteen, and every line that went was file-format
plumbing. `image()` already decodes PNG, JPEG and the rest, so the monty
version is not tied to the one format a hand-written parser can manage. The
pixels arrive as `Colour`, so `c.lum` is a static error and `c.luma` is a
number, where `px(x, y)[0]` is an anonymous integer that means whatever the
reader remembers.

The half that only monty can write is the join between the layers. A model
finds the thing, and pixels measure it:

```monty
let bar = shot.find("the tallest bar")[0]     # uncertain: is that a bar?
print(bar.x, bar.y, bar.width, bar.height)    # exact: that is where it is
print(shot[bar].pixels().tally()[0].value)    # exact: that is its colour
```

And the golden test, which is the reason most programs open a rendered file
at all:

```monty
test "the sidebar renders" {
  let shot = image("shots/sidebar.png")
  assert shot[50, 151] near colour("#1e1e2e") within 3
  assert shot near image("golden/sidebar.png") within 2
}
```

## What it adds

| Spelling | Type | Meaning |
|---|---|---|
| `img.width`, `img.height` | `num` | extent in pixels |
| `img.x`, `img.y` | `num` | top left in source coordinates, `0` for a whole image |
| `img[x, y]` | `Colour` | one pixel |
| `img[x0:x1, y]` | `Colour[]` | a row |
| `img[x, y0:y1]` | `Colour[]` | a column |
| `img[x0:x1, y0:y1]` | `Image` | a view |
| `img.pixels()` | `Colour[]` | every pixel of a view, row major |
| `c.r`, `c.g`, `c.b`, `c.a` | `num` | channels, 0 to 255 |
| `c.luma` | `num` | Rec. 709 luma, 0 to 255 |
| `c.hex` | `str` | `"#1e1e2e"` |
| `rgb(r, g, b)` | `Colour` | from channels, a fourth is the alpha |
| `colour("#1e1e2e")` | `Colour` | from CSS hex, 3, 4, 6 or 8 digits |
| `a near b within t` | `bool` | two colours, or two images of one size |
| `xs.tally()` | `{value: T, count: num}[]` | counts, commonest first |

No new keyword, and no program broke except one that compares two images
with `==`, which is refused below. `near` and `within` were already reserved.
`range(low, high)`, which the workload wants, turned out to exist already:
the interpreter and the checker both took two arguments and no page said so,
which is its own kind of missing documentation.

## The shape rule

An image is two-dimensional, so a subscript takes two keys. Each key is an
index or a slice, and **an index drops an axis**:

| Keys | Result |
|---|---|
| index, index | `Colour`, no axes left |
| slice, index | `Colour[]`, one axis left |
| index, slice | `Colour[]`, one axis left |
| slice, slice | `Image`, both axes left |

This is numpy's basic-indexing rule and Iverson's before it, and it is the
rule strings already followed in monty, where `s[3]` is a character and
`s[3:9]` is a string. Either bound may be omitted, so `img[:, 150]` is a whole row.

**x comes before y.** Boxes in this codebase are already `[x1, y1, x2, y2]`,
`find` returns them that way and the notebook draws them that way. numpy is
the other way round, row first, and a program moving between them will get it
wrong once. The rule is worth stating twice rather than choosing the other
order to match a library monty does not use.

Slicing a view is relative to the view, exactly as `s[2:5][0]` is relative to
the slice. Source coordinates are not lost, they are recovered from `.x` and
`.y`, which is what makes `shot[bar].x` meaningful.

## Colour

`Colour` is a nominal type, not the record `{r: num, g: num, b: num}`.
Structural records are the wrong shape for this in three ways. Every record
with those three fields would become a colour by accident. The canonical
presentation would be `{r: 30, g: 30, b: 46, a: 255}` where `#1e1e2e` is what
a person recognises. And `near` could not dispatch on it, because the checker
would be matching a field shape rather than a type, which is precisely the
"temporary schema language inside the real type system" DESIGN.md warns
about.

Four channels, 0 to 255, alpha included and never dropped: an image with
transparency that arrived as opaque has been silently changed, and DESIGN.md
forbids operations that silently discard information. A colour prints as
`#1e1e2e` when it is opaque and `#1e1e2ecc` when it is not.

There is no colour literal. `#` opens a comment in monty, and a second sigil
spent on one type would be a bad trade. `colour("#1e1e2e")` costs eight
characters and buys a checked parse.

`luma`, not `brightness` and not `luminance`. It is the Rec. 709 weighted sum
of the encoded channels, `0.2126r + 0.7152g + 0.0722b`, which is what a
program comparing rendered output means by how light a pixel is. True relative
luminance requires undoing the sRGB transfer function first, and a member
named `luminance` that did not do that would be wrong in the way Poynton has
spent thirty years objecting to. The linearised value can be added later under
the name it deserves.

Two colours compare with `==` exactly. That is the point of the layer.

## What a tolerance means for a colour

`docs/near.md` settles who gets a default tolerance, and the answer is
whoever has a mathematical fact to appeal to. Floats have one, so numbers get
a default. Embedding cosines do not, so strings are refused. Colours are the
second case dressed as the first. Two renders of one chart differ by
anti-aliasing, by JPEG quantisation, by a GPU's rounding, and none of those
has a size the language can know. So:

1. `near` on colours **requires** `within`. Without it, the error is
   `two colours have no default tolerance, state one` with the hint
   `near colour("#1e1e2e") within 3`.
2. The distance is the largest difference across the four channels, alpha
   included. `within 3` means no channel differs by more than 3.
3. It is not ΔE. A perceptual metric answers "would a person call these the
   same colour", and this layer is not asking that. It is asking whether the
   encoder wrote what the renderer meant. Chebyshev distance over channels is
   the honest metric for that question, it needs no colour space argument,
   and CIEDE2000 can arrive later as `deltae(a, b)`, a number, where its
   assumptions can be written down.
4. `near` on two images is the same verdict over every pixel, and requires
   equal extents. Different sizes is a run-time failure naming both, not a
   `false`, because a program comparing a 800×600 render against a 1600×1200
   one has a bug rather than a difference.
5. A failed image assertion prints what a person needs, not `<image a.png>`
   twice:

```text
assert failed: 4712 of 480000 pixels differ by more than 2
  worst at 48,151: #e9e6f3 against #1e1e2e
```

`==` between two images becomes a static error with the hint
`a near b within 0`. Today it compares handles, which is never what the
program means, and making it compare content would hide a full decode of two
files behind the cheapest-looking operator in the language.

## tally

`hist(d)` already exists, because monty believes a program should be able to
see the shape of its data. It works only on a distribution, so the exact
layer has no way to count anything. `tally` is the same idea over exact
values:

```monty
["a", "b", "a"].tally()      #=> [{value: "a", count: 2}, {value: "b", count: 1}]
```

Commonest first, ties in first-seen order, which makes the result stable
enough to assert on. It is a list method rather than a builtin because `map`,
`filter`, `reduce` and `join` already live there and this is the same kind of
thing.

The result is a record, so its type prints with its fields sorted,
`{count: num, value: str}[]`, while the value a tally builds keeps the order a
reader writes them in. The element type must have value equality, so `num`,
`str`, `bool`, `dur` and `Colour` qualify and records, media and functions do
not. That refusal is a
static error with a hint, and it is the honest boundary: grouping records by a
key is `group_by`, a different feature, and it belongs in a note of its own.

## Rules

1. The exact layer MUST NOT return evidence. A pixel is a fact, `width` is a
   fact, and neither is a `Dist`. DESIGN.md already forbids forcing
   uncertainty onto deterministic transforms; this is the same rule applied to
   measurement. Where the layers meet, the uncertainty stays in the selection:
   `shot.find("bar")[0]` is uncertain about what it found, and the pixels
   inside it are exact.
2. Attributes SHOULD be cheap and methods SHOULD do work. `width` reads a
   header, `pixels()` decodes and materialises. The spelling is the cost
   signal, which is DESIGN.md's rule about `img.width` against
   `img.score("looks professional")`.
3. A view MUST NOT decode. `img[0:100, 0:100]` builds a box, the same way
   `video[10s:12s]` builds a span today.
4. `pixels()` on a whole 4K frame materialises eight million values and SHOULD
   be spelled that way rather than hidden. A program that wants a summary
   slices first.
5. An out-of-range coordinate fails at run time, naming the extent, as a list
   index already does. A slice bound clamps, as a list slice already does.
   A negative index counts from the far edge, as it does on a list.
6. A view cannot extend past its source. A detector's box may hang off an
   edge, and monty clamps it, so `width` is always what `pixels()` will
   actually give. The alternative is an extent that disagrees with the
   pixels behind it, and a program cannot check anything against that.
7. A fractional coordinate fails rather than flooring, with the hint
   `floor(x)`. A pixel at 1.5 is a question about resampling that the program
   should ask out loud.
8. `rgb(300, 0, 0)` fails rather than clamping. Clamping is information
   thrown away in silence.
9. The interpreter MUST NOT contain a decoder. Pixels come through one door,
   `runtime().pixels(path, box)`, which is Pillow in process or the worker out
   of process, exactly as `crop` works today. Codecs are libraries, and that
   holds even for netpbm, which is tempting because it is fifteen lines.
10. Detection attributes stay closed. `r.label` and `r.conf` remain errors, and
    `docs/proposals/spatial.md` still owns them. This note opened `.x`, `.y`,
    `.width` and `.height`, because they are properties of any view, including
    one nobody detected.

## Against the checklist

DESIGN.md asks eight questions before anything joins the language.

1. **A general property of media programs?** Every image has extent and
   pixels. This is not one industry's vocabulary.
2. **Does the checker need to understand it?** Yes. The shape rule is a
   typing rule: `img[x, y]` is a `Colour` and `img[x0:x1, y]` is a `Colour[]`,
   decided statically from the subscript. `near` dispatches on `Colour`. A
   library handing back tuples gives the checker nothing to reason about.
3. **Laziness, fusion or source preservation?** A view must not decode, a
   slice of a slice must compose, and `.x`/`.y` are source preservation, the
   property that already separates a monty `Region` from a cropped file.
4. **Can several providers implement one contract?** Yes, and two already do:
   in-process Pillow and the worker, the same split `crop` uses.
5. **Would a library lose information or safety?** Yes. A library receives a
   path, loses the view relationship, and cannot stop a program from reading
   detector coordinates as pixel coordinates or from comparing images of
   different sizes.
6. **Is cost visible?** Yes, by the rule above: attributes are cheap, methods
   materialise, and no operation in the layer calls a model or the network.
7. **Does it compose beyond one domain?** Yes. A video frame is an `Image`, so
   `film.frames(every: 1s)[0][10, 10]` worked the day this landed, and the same
   argument extends to audio samples.
8. **Can it be explained without naming a model?** No model appears anywhere
   in it. Of every note in `docs/`, this is the only one that can say that.

Eight for eight.

## Cost and decoding

`width` and `height` read the header. Pillow gives both without decoding a
row, so the cheap spelling is honest.

`pixels()` decodes once per `(path, box)` and keeps the buffer in the
process. The key is the file's path, modification time and size rather than a
content hash, because hashing reads the whole file and this cache exists to
avoid reading it; a file rewritten under a watching program decodes again.
The cache is bounded by bytes and not by entries, because one 4K frame is
33MB, and it evicts the oldest. Nothing goes in the disk cache: that cache
exists so a program does not pay a model twice, and a decode is not a model
call.

Without Pillow the worker crops first and writes a raw RGBA buffer, so only
the requested view crosses the pipe rather than a 4K frame, and the
interpreter reads bytes it does not have to parse.

`near` on two images compares rows as bytes and only walks the pixels of a
row that differs, because a golden test that passes is the common case. Two
identical 800x400 renders settle in 14ms, and 320,000 differing pixels take
160ms, so a failing 4K comparison is a few seconds.

## Future

- **`Mask`**, which DESIGN.md already lists among the core types.
  `img.where(fn(c: Colour) -> bool)` gives one, `mask.count()` and
  `mask.box()` answer "how much of this is background" and "where is the ink",
  and `img[mask]` selects. That is the natural home for the sawtooth question
  the workload above answers by eye.
- **`a.diff(b) -> Image?`**, the bounding box of the pixels where two renders
  disagree, which is what a person wants the moment a golden assertion fails.
- **Audio samples.** `call[10s]` is an amplitude, `call.samples()` is a list,
  and every argument in this note applies unchanged. Video frames need
  nothing, being images already.
- **`deltae(a, b)`**, perceptual colour distance, as a number with its
  assumptions documented rather than as a tolerance with them hidden.
- **A terminal presentation.** `hist` renders a distribution; a `View` that
  renders a small crop as characters would make the second loop in the
  workload disappear, which is a presentation question rather than an access
  one.
- **Colours in patterns.** `match c { colour("#1e1e2e") => ... }` needs
  literal patterns for a nominal type, which the pattern checker does not do
  yet.
- **Fusion.** Once masks and per-pixel functions exist, a chain of them is a
  pipeline a compiler could fuse rather than materialise, which is the problem
  Halide exists to solve and the point at which laziness stops being a rule
  and starts being an optimisation.

## How it is built

- `monty/ast.py`. `Span(start, stop)` (line 104) and `Pick(obj, x, y)`
  (line 110), where each axis is an expression or a `Span`.
- `monty/parser.py`. `subscript` (line 965) reads one key, and a comma makes
  it two. One key still builds `Index` or `Slice`, so nothing about existing
  subscripts changed. No lexer change: no new token and no new keyword.
- `monty/types.py`. `COLOUR = Opaque("Colour")` (line 48), in the parser's
  type name table (`monty/parser.py:10`) so a signature can say `Colour`.
- `monty/check.py`. `pick` (line 1554) is the shape rule; `OPAQUE_ATTRS`
  (line 2041) is the member table, consulted by `attr_expr` before its "has no
  field" error and giving a `Region` asking for `label` a hint that names
  `spatial.md`; `tolerance` (line 1374) is the shared refusal behind `near` on
  colours and images; `equality` refuses two images; `_rgb` (line 1858) and
  `_list_tally` (line 2112) are the new builtin and list method.
- `monty/interp.py`. `eval_pick` (line 796) dispatches the four shapes;
  `_tally` (line 1150) counts; `pixel_detail` (line 549) is what a failed
  image assertion prints; `_near` grew a `Colour` and an `MImage` case.
- `monty/media.py`. `Colour` (line 78) is a frozen dataclass with `luma`,
  `distance` and a `monty_repr` that returns the hex; `colour_of_hex`
  (line 129) parses the CSS forms; `MImage` gained `bounds`, `extent`, `attr`,
  `at` (line 334), `row`, `column`, `view` (line 362), `m_pixels` (line 374)
  and `compare` (line 383).
- `monty/runtime.py`. `size` (line 103) reads a header and `pixels`
  (line 119) is the one decode door, Pillow in process or the worker out of
  it, with the byte-bounded buffer cache described above.
- `monty/providers/worker.py`. `op_size` and `op_pixels` (line 136) beside
  `op_crop`, writing a raw RGBA buffer to the scratch directory and returning
  its path with the extent, so only the requested view crosses the pipe.
- `monty/display.py`. `render` (line 281) carries a
  `application/vnd.monty.colour+json` payload, and `_list_data` was lifted out
  of `render` to keep it under the complexity lint. `monty/notebook.py`
  (line 530) draws it as a swatch beside the hex and the luma.
- `monty/format.py`. `pick_source` (line 419), so `monty fmt` round-trips a
  two-key subscript and `tests/test_roundtrip.py` covers it over the whole
  corpus.
- `monty/lsp.py` and `editors/vscode/syntaxes/monty.tmLanguage.json`. Hovers
  and completions for `rgb`, `colour`, `pixels` and `tally`, and `Colour` in
  the type pattern the website highlights with.
- `monty/builtins.mt`. Descriptions for `rgb` and `colour`, and the second
  `range` argument written down at last. `tests/test_doc.py` fails without
  them, which is the point of that file.
- `pyproject.toml`. Pillow joins the dev group. It is a small pure wheel,
  unlike the rest of the `media` extra, and without it the exact layer would
  be the one part of the language its own test suite cannot run.
- `examples/chart.ppm`. An eight by six fixture in P3, which is ASCII, so the
  picture a test asserts on is legible in the diff.
- Tests. `tests/test_pixels.py` is 44 of them: the shape rule as types and as
  values, the coordinate order, relative slicing, clamping, both coordinate
  failures, colour parsing and presentation, the tolerance refusals, the
  failed-assertion report, `tally` ordering and ties, and the join with
  `find`. `tests/golden/pixels.mt` pins the transcript,
  `tests/test_format.py` the formatting, and `tests/test_guide.py` runs every
  example on the guide page.

## Sources

- Lee, [Media-native programming languages](https://stream.thesephist.com/updates/1634798898)
  (2021). The essay this language answers, and the analogy this note takes
  literally: C works with bytes as current languages work with pixels, and
  text escaped that by getting both layers rather than by replacing the low
  one.
- Pike, [Strings, bytes, runes and characters in Go](https://go.dev/blog/strings)
  (2013). A first-class text type keeps exact indexing underneath its
  semantic operations, and says which is which.
- [NumPy basic indexing](https://numpy.org/doc/stable/user/basics.indexing.html).
  The rule that an integer index drops a dimension and a slice keeps it.
- Iverson, [Notation as a Tool of Thought](https://dl.acm.org/doi/10.1145/358896.358899)
  (Turing lecture, 1980). Indexing and reduction as an algebra rather than a
  library.
- [Rec. ITU-R BT.709](https://www.itu.int/rec/R-REC-BT.709), the luma
  coefficients, and Poynton,
  [YUV and luminance considered harmful](https://poynton.ca/PDFs/YUV_and_luminance_harmful.pdf)
  (2003), for why the member is called `luma`.
- [CSS Color Module Level 4, hex notation](https://www.w3.org/TR/css-color-4/#hex-notation).
  The three, six and eight digit forms `colour()` accepts.
- Sharma, Wu and Dalal,
  [The CIEDE2000 color-difference formula](https://doi.org/10.1002/col.20070)
  (2005). The perceptual metric this note declines to make the default
  tolerance.
- [Playwright, `toHaveScreenshot`](https://playwright.dev/docs/api/class-locatorassertions#locator-assertions-to-have-screenshot-1).
  Pixel tolerance as a number the test states, the shape `near ... within`
  already has.
- [Pillow, `Image.getpixel`](https://pillow.readthedocs.io/en/stable/reference/Image.html#PIL.Image.Image.getpixel).
  The baseline API, and the implementation behind the in-process door.
- Ragan-Kelley et al., [Halide](https://doi.org/10.1145/2491956.2462176)
  (PLDI 2013). Separating what pixels are computed from how, for the day the
  Future section's per-pixel functions want fusing.
