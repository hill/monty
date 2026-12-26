# Pixels, the exact layer

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented.

> `find` tells you what objects appear in a picture, but previously nothing in
> Monty could tell you what the picture actually contains at the pixel level. A
> language that can only ask a model about an image is not media-native; it is
> model-native.

The essay that inspired Monty draws an analogy with text. Strings became
first-class values when languages gave programmers both semantic operations
such as `s.contains("cat")` and exact access such as `s[3]`. Monty had the
semantic half for images, but it lacked the exact half. `find`, `count`, `text`,
`ask`, and `~` all call a model, cost money and time, and return judgements.
You could not even read the width of an `Image`.

That gap became obvious the first time a program tried to check its own output.
Suppose that a renderer writes a chart, a browser captures a screenshot, or a
plotting library saves a file. You often want to check whether the left edge is
straight and whether a band uses one solid colour. The exact answer already sits
in the image file, yet reading it used to require leaving Monty altogether.

The [pixels](guide/pixels.md) guide is the tutorial. This note explains the
reasoning behind the design and records the decisions that a reader would
otherwise have to reconstruct from the code.

## The workload

Reading a rendered chart in Python used to require boilerplate like this:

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

That takes thirteen lines, and eight of them exist only to parse a file header
and index raw bytes. Even then, the script reads exactly one uncompressed
format. Here is the same task in Monty:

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

That output comes from running `tests/golden/pixels.mt` against an eight by
six fixture. The staircase in the luma map is the anti-aliased edge that the
Python script was inspecting, and `#8a8895` is the blended colour along that
edge. Finding that blend is the whole job.

The Monty version takes seven lines instead of thirteen because every line of
file-format plumbing is gone. Because `image()` already decodes PNG, JPEG, and
other formats, the program is not limited to the single format that a
hand-written parser can handle. Pixels arrive as `Colour` values rather than
raw tuples, which means that `c.lum` is caught as a static error and `c.luma`
is a typed number. In contrast, `px(x, y)[0]` in Python is an anonymous integer
whose channel meaning depends on what the reader remembers.

The part that only Monty can express directly is the join between the two
layers. A model finds the object, and exact pixel operations measure it:

```monty
let bar = shot.find("the tallest bar")[0]     # uncertain: is that a bar?
print(bar.x, bar.y, bar.width, bar.height)    # exact: that is where it is
print(shot[bar].pixels().tally()[0].value)    # exact: that is its colour
```

And here is a golden test, which is the main reason that programs open rendered
images at all:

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

This design adds no new keywords and breaks no existing programs except any
code that compares two images with `==`, which is refused as explained below.
Both `near` and `within` were already reserved. `range(low, high)`, which the
workload needs, already existed: both the interpreter and the checker accepted
two arguments, even though no documentation page mentioned it.

## The shape rule

Because an image is two-dimensional, a subscript takes two keys. Each key is
either an index or a slice, and **an index drops an axis**:

| Keys | Result |
|---|---|
| index, index | `Colour`, no axes left |
| slice, index | `Colour[]`, one axis left |
| index, slice | `Colour[]`, one axis left |
| slice, slice | `Image`, both axes left |

This follows NumPy's basic indexing rule and Iverson's earlier design. It also
matches how strings already work in Monty, where `s[3]` yields a character and
`s[3:9]` yields a string. You can omit either bound of a slice; for example,
`img[:, 150]` selects an entire row.

**x comes before y.** Bounding boxes in this codebase already use
`[x1, y1, x2, y2]`. `find` returns boxes in that order, and the notebook draws
them in that order. NumPy uses row-first order instead, which can trip up
programmers who switch between the two. Keeping one consistent coordinate order
across Monty avoids that mistake, even though it differs from NumPy.

Slicing a view is relative to that view, just as `s[2:5][0]` is relative to the
slice. Source coordinates are not lost because you can recover them from `.x`
and `.y`. That is what makes `shot[bar].x` meaningful.

## Colour

`Colour` is a nominal type rather than the record `{r: num, g: num, b: num}`.
A structural record would cause three problems. First, every record that
happens to have those three fields would accidentally count as a colour.
Second, the canonical display form would be `{r: 30, g: 30, b: 46, a: 255}`
instead of `#1e1e2e`, which is far easier for a reader to recognise. Third,
`near` could not dispatch cleanly on it, because the checker would have to
match a field shape rather than a proper type. That is precisely the "temporary
schema language inside the real type system" that DESIGN.md warns against.

Each colour stores four channels from 0 to 255, and alpha is always preserved.
Dropping alpha would silently alter any image that contains transparency, and
DESIGN.md forbids operations that silently discard information. A colour prints
as `#1e1e2e` when it is opaque and as `#1e1e2ecc` when it is not.

Monty has no colour literal. The `#` character already opens a comment, and
spending a second sigil on a single type would be a poor trade. Writing
`colour("#1e1e2e")` adds eight characters and gives you a checked parse.

The lightness member is named `luma`, not `brightness` and not `luminance`. It
computes the Rec. 709 weighted sum of the encoded channels,
`0.2126r + 0.7152g + 0.0722b`. That matches what you usually want when
comparing rendered output. True relative luminance requires undoing the sRGB
transfer function first. Calling this member `luminance` without linearising
would be inaccurate in the exact way that Poynton has criticised for thirty
years. Linearised relative luminance can be added later under its proper name.

Two colours compare for exact equality with `==`. Exact comparison is the whole
point of this layer.

## What a tolerance means for a colour

`docs/near.md` explains which types get a default tolerance: a type qualifies
only when there is a mathematical fact that determines the tolerance. Floating-
point numbers have such a fact, which justifies a default for numbers. Embedding
cosines do not, which is why strings are refused. Colours fall into the second
category even though they look numeric. Two renders of the same chart can
differ because of anti-aliasing, JPEG quantisation, or GPU rounding, and Monty
cannot know how large those differences ought to be. Therefore:

1. Using `near` on colours **requires** `within`. Without it, the checker
   reports `two colours have no default tolerance, state one` with the hint
   `near colour("#1e1e2e") within 3`.
2. The distance is the largest absolute difference across the four channels,
   including alpha. Writing `within 3` means that no channel differs by more
   than 3.
3. This distance is not ΔE. A perceptual metric answers whether a person would
   call two colours the same, which is not the question that this layer asks.
   Here you want to check whether the encoder wrote what the renderer produced.
   Chebyshev distance across channels answers that question directly and needs
   no colour-space argument. CIEDE2000 can be added later as `deltae(a, b)`,
   which returns a number and documents its assumptions explicitly.
4. Using `near` on two images applies the same per-pixel check and requires
   both images to have the same dimensions. Comparing images of different sizes
   fails at run time and names both extents rather than returning `false`. A
   program that compares an 800×600 render against a 1600×1200 render almost
   certainly has a bug rather than a small visual difference.
5. When an image assertion fails, Monty prints useful diagnostics instead of
   printing `<image a.png>` twice:

```text
assert failed: 4712 of 480000 pixels differ by more than 2
  worst at 48,151: #e9e6f3 against #1e1e2e
```

Comparing two images with `==` is now a static error with the hint
`a near b within 0`. Previously `==` compared image handles, which is rarely
what you intend. Changing `==` to compare pixel contents would hide a full
decode of two image files behind the cheapest-looking operator in the language.

## tally

Monty already provides `hist(d)` so that you can inspect the shape of a
distribution. Because `hist` works only on distributions, the exact layer
previously had no way to count values. `tally` brings the same idea to exact
lists:

```monty
["a", "b", "a"].tally()      #=> [{value: "a", count: 2}, {value: "b", count: 1}]
```

Results appear most common first, and ties keep their first-seen order. That
ordering makes the output deterministic enough to assert on directly. `tally`
is a list method rather than a builtin because `map`, `filter`, `reduce`, and
`join` are already list methods.

Because the result contains records, its type prints with sorted field names:
`{count: num, value: str}[]`. However, the runtime value that `tally` builds
keeps the fields in the order that a reader writes them (`value`, then `count`).
The element type must support value equality. That means `num`, `str`, `bool`,
`dur`, and `Colour` are allowed, while records, media values, and functions are
refused. The checker rejects unsupported element types with a static error and
a hint. Grouping records by a key is a separate operation (`group_by`) that
belongs in its own design note.

## Rules

1. The exact layer MUST NOT return evidence. A pixel is a fact, and `width` is
   a fact; neither one is a `Dist`. DESIGN.md already forbids forcing
   uncertainty onto deterministic operations, and measurement follows the same
   rule. Where the two layers meet, uncertainty stays in the selection:
   `shot.find("bar")[0]` is uncertain about what object it found, while the
   pixels inside that box are exact.
2. Attributes SHOULD be cheap, and methods SHOULD do the work. `width` reads a
   file header, whereas `pixels()` decodes and materialises pixel data. That
   spelling signals cost to the reader, matching DESIGN.md's distinction between
   `img.width` and `img.score("looks professional")`.
3. A view MUST NOT decode image data. `img[0:100, 0:100]` only records a box,
   in the same way that `video[10s:12s]` only records a span.
4. `pixels()` on a full 4K frame materialises eight million values. That cost
   SHOULD stay explicit in the method call rather than being hidden behind an
   attribute. If you only need a summary, slice first.
5. An out-of-range coordinate fails at run time and names the extent, just as
   an out-of-range list index does. Slice bounds clamp like list slices, and
   negative indices count back from the far edge like list indices.
6. A view cannot extend past its source image. If a detector returns a box that
   hangs off an edge, Monty clamps it. That guarantees `width` always matches
   the number of pixels that `pixels()` returns, preventing subtle mismatches
   during checks.
7. A fractional coordinate fails instead of flooring, with the hint
   `floor(x)`. Asking for a pixel at `1.5` raises a question about resampling
   that the program should state explicitly.
8. `rgb(300, 0, 0)` fails instead of clamping, because clamping silently
   discards information.
9. The interpreter MUST NOT contain an image decoder. All pixel reads go
   through one interface, `runtime().pixels(path, box)`, which runs Pillow in
   process or delegates to the out-of-process worker, just as `crop` does.
   Codecs belong in libraries, even for simple formats like netpbm where a
   fifteen-line parser might look tempting.
10. Detection attributes stay closed. `r.label` and `r.conf` remain errors, and
    `docs/proposals/spatial.md` still governs them. This design added only
    `.x`, `.y`, `.width`, and `.height`, because those are properties of every
    view, including views that no detector created.

## Against the checklist

DESIGN.md asks eight questions before a feature enters the language.

1. **Is it a general property of media programs?** Yes. Every image has an
   extent and pixels, regardless of domain or industry.
2. **Does the checker need to understand it?** Yes. The shape rule is a typing
   rule: the checker decides statically from the subscript that `img[x, y]` is
   a `Colour` and `img[x0:x1, y]` is a `Colour[]`. It also dispatches `near`
   on `Colour`. A library that returned raw tuples would give the checker
   nothing to reason about.
3. **Does it involve laziness, fusion, or source preservation?** Yes. A view
   must not decode eagerly, a slice of a slice must compose, and `.x`/`.y`
   preserve source coordinates. That coordinate preservation is what already
   distinguishes a Monty `Region` from a cropped file.
4. **Can several providers implement one contract?** Yes, and two already do:
   in-process Pillow and the out-of-process worker, matching the split that
   `crop` uses.
5. **Would a library lose information or safety?** Yes. A library only receives
   a file path. It loses the view relationship and cannot stop a program from
   confusing detector coordinates with pixel coordinates or from comparing
   images of different sizes.
6. **Is cost visible?** Yes. Attributes are cheap, methods materialise data,
   and no operation in the exact layer calls a model or uses the network.
7. **Does it compose beyond one domain?** Yes. A video frame is already an
   `Image`, which meant that `film.frames(every: 1s)[0][10, 10]` worked right
   away. The same design extends naturally to audio samples.
8. **Can it be explained without naming a model?** Yes. No model appears
   anywhere in this design. Among the notes in `docs/`, this is the only one
   that can make that claim.

That satisfies all eight checks.

## Cost and decoding

`width` and `height` read only the image header. Pillow returns both without
decoding a single pixel row, matching the cheap attribute spelling.

`pixels()` decodes each `(path, box)` once and keeps the buffer in memory for
the lifetime of the process. The cache key combines the file path, modification
time, and size instead of hashing file contents. Hashing would read the entire
file from disk, defeating the purpose of caching. If a watched file changes on
disk, Monty decodes it again. The cache limit is measured in bytes rather than
entry count, because one 4K frame occupies 33 MB. When full, the cache evicts
the oldest entry. Nothing is written to the disk cache, because the disk cache
exists to avoid paying twice for model calls rather than local decodes.

When Pillow is not available in process, the worker crops first and writes a
raw RGBA buffer. That sends only the requested view across the pipe instead of
an entire 4K frame, and the interpreter reads raw bytes directly without
parsing them.

When `near` compares two images, it checks each row as raw bytes and walks
individual pixels only in rows that differ. That fast path optimises the common
case of a passing golden test. Two identical 800×400 renders finish in 14 ms,
while 320,000 differing pixels take 160 ms. A failing 4K comparison therefore
takes only a few seconds.

## Future

- **`Mask`**, which DESIGN.md already lists among the core types.
  `img.where(fn(c: Colour) -> bool)` can return a mask, `mask.count()` and
  `mask.box()` can answer how much of an image is background and where the ink
  sits, and `img[mask]` can select pixels. That will give a clean solution for
  the jagged-edge check that the workload above currently inspects by eye.
- **`a.diff(b) -> Image?`**, returning the bounding box of the pixels where
  two renders disagree. That is usually the first thing that you want to see
  when a golden assertion fails.
- **Audio samples.** `call[10s]` can return an amplitude and `call.samples()`
  can return a list, applying every rule in this note unchanged. Video frames
  need no changes because they are already images.
- **`deltae(a, b)`**, returning perceptual colour distance as a number with its
  assumptions documented clearly, rather than hiding those assumptions inside a
  default tolerance.
- **A terminal presentation.** `hist` already renders a distribution. A `View`
  that renders a small crop as characters would eliminate the second loop from
  the workload above. That is a presentation feature rather than an access
  primitive.
- **Colours in patterns.** Supporting `match c { colour("#1e1e2e") => ... }`
  requires literal patterns for nominal types, which the pattern checker does
  not yet implement.
- **Fusion.** Once masks and per-pixel functions exist, chains of them form
  pipelines that a compiler could fuse instead of materialising intermediate
  images. That is the problem that Halide solves, and it is the point at which
  laziness becomes an optimisation rather than just a rule.

## How it is built

- `monty/ast.py`: Adds `Span(start, stop)` and `Pick(obj, x, y)`, where each
  axis is either an expression or a `Span`.
- `monty/parser.py`: `subscript` reads one key, and a comma turns it into two.
  A single key still produces `Index` or `Slice`, leaving existing subscripts
  unchanged. This required no lexer changes, no new tokens, and no new
  keywords.
- `monty/types.py`: Defines `COLOUR = Opaque("Colour")`, registered in the
  parser's type name table (`monty/parser.py:8-15`) so that signatures can
  write `Colour`.
- `monty/check.py`: `pick` implements the shape rule. `OPAQUE_ATTRS` holds the
  member table that `attr_expr` checks before raising its "has no field" error.
  When a `Region` asks for `label`, the hint points to `spatial.md`.
  `tolerance` enforces the shared refusal behind `near` on colours and images,
  and `equality` refuses `==` between two images. `rgb` and the `tally` list
  method are the new builtin and method.
- `monty/interp.py`: `eval_pick` dispatches the four subscript shapes, `_tally`
  counts elements, and `pixel_detail` formats the report for failed image
  assertions. `_near` adds cases for `Colour` and `MImage`.
- `monty/media.py`: `Colour` is a frozen dataclass with `luma`, `distance`, and
  a `monty_repr` that returns the hex string. `colour_of_hex` parses CSS hex
  formats. `MImage` adds `bounds`, `extent`, `attr`, `at`, `row`, `column`,
  `view`, `m_pixels`, and `compare`.
- `monty/runtime.py`: `size` reads an image header. `pixels` is the single
  decode entry point (in-process Pillow or out-of-process worker) with the
  byte-bounded buffer cache described above.
- `monty/providers/worker.py`: Adds `op_size` and `op_pixels` beside `op_crop`.
  The worker writes a raw RGBA buffer to the scratch directory and returns its
  path and extent, keeping the full frame off the pipe.
- `monty/display.py`: `render` includes an `application/vnd.monty.colour+json`
  payload. `_list_data` was extracted from `render` to satisfy the complexity
  lint. `monty/notebook.py` draws the colour as a swatch beside its hex code
  and luma.
- `monty/format.py`: Adds `pick_source` so that `monty fmt` round-trips
  two-key subscripts. `tests/test_roundtrip.py` covers it across the corpus.
- `monty/lsp.py` and `editors/vscode/syntaxes/monty.tmLanguage.json`: Adds
  hover and completion support for `rgb`, `colour`, `pixels`, and `tally`, and
  adds `Colour` to the type pattern used for syntax highlighting on the website.
- `monty/builtins.mt`: Documents `rgb`, `colour`, and the second argument to
  `range`. `tests/test_doc.py` fails without those entries.
- `pyproject.toml`: Adds Pillow to the dev group. Unlike the rest of the
  `media` extra, Pillow is a small pure wheel. Without it, the exact layer
  would be the only part of the language that the test suite could not run.
- `examples/chart.ppm`: An eight by six fixture in ASCII P3 format, which keeps
  the test image readable inside git diffs.
- Tests: `tests/test_pixels.py` contains 44 tests covering the shape rule for
  both types and values, coordinate order, relative slicing, clamping, both
  coordinate errors, colour parsing and display, tolerance refusals, failed
  assertion reports, `tally` ordering and ties, and the join with `find`.
  `tests/golden/pixels.mt` records the expected transcript,
  `tests/test_format.py` checks formatting, and `tests/test_guide.py` runs
  every example on the guide page.

## Sources

- Lee, [Media-native programming languages](https://stream.thesephist.com/updates/1634798898)
  (2021). The essay that inspired Monty. It uses the same analogy: current
  languages handle pixels the way C handles raw bytes, and text escaped that
  limitation by gaining a semantic layer alongside exact indexing rather than
  replacing the lower layer.
- Pike, [Strings, bytes, runes and characters in Go](https://go.dev/blog/strings)
  (2013). Shows how a dedicated text type keeps exact indexing underneath its
  semantic operations and distinguishes between the two.
- [NumPy basic indexing](https://numpy.org/doc/stable/user/basics.indexing.html).
  Establishes the rule that an integer index drops a dimension while a slice
  preserves it.
- Iverson, [Notation as a Tool of Thought](https://dl.acm.org/doi/10.1145/358896.358899)
  (Turing lecture, 1980). Treats indexing and reduction as an algebra rather
  than a library.
- [Rec. ITU-R BT.709](https://www.itu.int/rec/R-REC-BT.709) defines the luma
  coefficients, and Poynton,
  [YUV and luminance considered harmful](https://poynton.ca/PDFs/YUV_and_luminance_harmful.pdf)
  (2003), explains why this member is called `luma`.
- [CSS Color Module Level 4, hex notation](https://www.w3.org/TR/css-color-4/#hex-notation).
  Defines the three-, four-, six-, and eight-digit hex forms that `colour()`
  accepts.
- Sharma, Wu and Dalal,
  [The CIEDE2000 color-difference formula](https://doi.org/10.1002/col.20070)
  (2005). The perceptual metric that this note declines to use as the default
  tolerance.
- [Playwright, `toHaveScreenshot`](https://playwright.dev/docs/api/class-locatorassertions#locator-assertions-to-have-screenshot-1).
  Expresses pixel tolerance as an explicit number in the test, matching the
  shape that `near ... within` already uses.
- [Pillow, `Image.getpixel`](https://pillow.readthedocs.io/en/stable/reference/Image.html#PIL.Image.Image.getpixel).
  The baseline API and the implementation behind the in-process pixel reader.
- Ragan-Kelley et al., [Halide](https://doi.org/10.1145/2491956.2462176)
  (PLDI 2013). Separates what pixels are computed from how they are computed,
  providing a model if per-pixel functions are later fused.
