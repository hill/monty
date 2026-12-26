# Spatial and temporal relations

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Not implemented.

> A region has extent, so "left of" is a question the language can answer
> without a model, and the answer must carry the detections' evidence.

`photo.find("person")` returns regions with boxes and evidence. Today a
program can filter them with `@` and crop with `photo[r]`, and that is all.
It cannot ask whether a person stands left of a bus, whether a label sits
inside a bottle, or whether one clip happened during another, without
computing it from the extents `docs/pixels.md` opened. This note adds
relations as operators. They read as a query, and the result keeps the
evidence of every detection that took part.

```monty
let people = photo.find("person")
let buses = photo.find("bus")
people leftof buses @ 0.5
if (people[0] near buses[0]) @ 0.5 {
  print("someone is standing by the bus")
}
let walkers = vid.find("person") during vid.find("bus")
```

## Operators

| Word | Applies to | Meaning |
|---|---|---|
| `leftof` | `Region` | the whole box lies left of the other |
| `rightof` | `Region` | the whole box lies right of the other |
| `above` | `Region` | the whole box lies above the other |
| `below` | `Region` | the whole box lies below the other |
| `overlaps` | `Region`, `Clip` | the boxes or time spans share interior |
| `inside` | `Region` | the box lies within the other |
| `near` | `Region` | the gap is small relative to the boxes |
| `before` | `Clip` | the span ends before the other starts |
| `after` | `Clip` | the span starts after the other ends |
| `during` | `Clip` | the span lies within the other |

All ten sit at comparison precedence beside `in`, so `people leftof buses @
0.5` is `(people leftof buses) @ 0.5` and `a leftof b and c above d` needs no
parentheses. All ten become reserved words, which is a breaking change for
any program that used one as a name.

## Shapes and types

| Left | Right | Result |
|---|---|---|
| `Region` | `Region` | `Dist[bool]` |
| `list[Region]` | `Region` | `list[Region]` |
| `Region` | `list[Region]` | `list[Region]` |
| `list[Region]` | `list[Region]` | `list[Region]` |

The same four shapes hold for `Clip`. A list result holds the left items
that relate to at least one right item, in their original order, so `@`
filters it and the notebook draws it as an overlay on the one image.

Mixing `Region` and `Clip` is a type error. A temporal word on regions, or a
spatial word on clips, is a type error with a hint naming the right word.
`overlaps` takes its meaning from the operand type. A plain `Image` or
`Video` is an error with the hint "use find()", because the nine directional
words are about detections. `near` is the exception: on anything but two
regions it already means pixel comparison, `docs/pixels.md`, so this note
adds only the region-to-region case to it.

A pair result is a `Dist[bool]`, so `if a near b { }` is the familiar
"branching on a distribution" error and `@` or `p()` is the fix.

## Geometry

The directional relations are Allen's interval relations applied to the x
and y projections of the boxes. This is the rectangle algebra. `leftof` means
a's x interval lies entirely before b's, `above` means a's y interval lies
entirely before b's. Image coordinates grow downward, so `above` means the
smaller y.

`overlaps` and `inside` are groupings of the RCC-8 relations. `overlaps` is
true when the boxes are neither disconnected nor merely touching, so they
share interior on both axes. `inside` is true when a is a tangential or
non-tangential proper part of b, or equal to it, so a's x and y intervals
both lie within b's.

For clips the same interval relations apply to `(start, end)` in seconds.
`before` and `after` are Allen's before and after. `during` is Allen's
during, starts, finishes or equals. `overlaps` is any shared interior.

`near` is a judgement call. It is true when the gap between the nearest
edges is smaller than half the longer side of the larger box. The rule is
scale-relative, so it works the same on a thumbnail and a 4K frame, and it
takes no parameter, because an operator with a tolerance argument is a
function. A program that needs a specific distance computes it from `r.x`,
`r.y`, `r.width` and `r.height`, which `docs/pixels.md` opened. That note
also took `near` on an image and a region for pixel comparison, so this one
lands only on the region-to-region case.

The word already exists at comparison precedence for numbers, durations,
colours and images, `docs/near.md`, so the region case extends that operator
rather than adding one, the same type dispatch `in` and `overlaps` use.

## Evidence

A pair result combines geometry with the two detections' evidence.
Geometry is crisp. The boxes either satisfy the relation or they do not.
Evidence is the product of the two Bernoullis, computed by lifting over the
two memoised sample vectors (`_detection_evidence` at `monty/media.py:204-215`),
so a region used twice stays correlated as it does everywhere else in monty.

```text
p(a leftof b) = geometry(a, b) * p(a) * p(b)
```

For a list result each kept region is a copy of the left item with its
confidence multiplied by the chance that at least one right item is real,
a noisy-OR across the matches.

```text
conf' = conf(a) * (1 - product(1 - conf(b)) for matching b)
```

A region never relates to itself, by path and box, so `people near people`
means other people.

This treats detector scores as probabilities. DESIGN.md warns against that,
and the warning stands. The note keeps the trade-off visible rather than
hiding it. The `in` operator already makes the same assumption with the same
noisy-OR (`monty/media.py:281-290`), the provenance chips show which model
produced the score, and calibration is a provider concern that belongs in the
evidence type when it arrives.

## Rules

1. A relation SHOULD NOT call a model. It reads boxes and times that `find`
   already produced and cached.
2. A relation SHOULD NOT take a tolerance or any other argument. Fixed
   meanings make the words composable and readable.
3. A relation SHOULD preserve the source. The returned regions keep their
   path, box, label and provenance, so `photo[r]` and `r.text()` still work.
4. The checker SHOULD NOT widen `Clip` to `Video` in a relation result, as
   slicing does today. Evidence must survive.
5. Evidence attributes SHOULD stay closed. `r.label` and `r.conf` are static
   errors that name this note, and it does not open them. Extent is a
   different question and `docs/pixels.md` answered it: every view, detected
   or not, has `x`, `y`, `width` and `height`.

Against the DESIGN.md decision checklist, relations are a general property
of media programs, the checker must understand them to refuse a branch on
evidence, they preserve source and provenance, and they compose across images
and video. A library could compute the geometry but could not stop a program
from treating the result as a bool.

## Future

Spatio-temporal queries, such as "a person left of a bus while the bus is
stopped", need two things the runtime discards today. `MVideo.m_find`
(`monty/media.py:683-702`) keeps only the best confidence per run of frames
and throws away the per-frame regions. `m_frames` (`monty/media.py:664-678`)
returns bare images with no timestamps. Once a clip carries its regions, the
same operators apply frame by frame.

After that, pattern values in the SNOBOL sense. `find` would accept a
relation pattern, so `photo.find("person" leftof "car")` asks the detector
for both labels and relates the results. That is the point at which monty
becomes a spatial query language rather than a language with spatial
operators.

## Proposed implementation

- `monty/lexer.py`. `SPATIAL` and `TEMPORAL` frozensets, both added to
  `KEYWORDS`.
- `monty/parser.py`. The comparison loop (line 223) also accepts the ten
  keywords.
- `monty/format.py`. All ten join `PRECEDENCE` at the comparison level.
- `monty/relations.py` (new, pure). `interval(a1, a2, b1, b2, op)` for Allen
  on one axis, `box_relation(a, b, op)`, `gap(a, b)` as the distance between
  nearest edges, `clip_relation(a, b, op)`, and `relate(op, left, right,
  line)` which handles the four shapes and builds results.
- `monty/media.py`. `Region.with_conf(conf)` and `Clip.with_conf(conf)` that
  copy a detection with a new confidence and the same `via`. `Clip.__init__`
  resolves a provider to set `via`, so the helper must reuse the existing
  evidence rather than resolve again.
- `monty/check.py`. `Checker.binary` (line 401) dispatches the ten words to
  a `relation` rule that unwraps lists, checks `Region` or `Clip`, matches
  the word to the type, and returns `Dist[bool]` or the list type.
- `monty/interp.py`. `binary` (line 114) calls `relations.relate`.
- `monty/lsp.py` and the TextMate grammar. Keyword and hover entries.
- Tests. A new `tests/test_relations.py` uses the two boxes the fake
  detector returns, `[10, 20, 110, 220]` at 0.9 and `[200, 40, 320, 260]` at
  0.6. A is left of B, they do not overlap, neither is above the other, and
  they are near. Pure tests cover every word on both axes plus touching and
  equal intervals. Language tests check `h[0] leftof h[1]` has probability
  near 0.54, the list form keeps one region at 0.54, `h near h` excludes
  self, and the result renders as an image overlay. Clip tests build `Clip`
  objects on a placeholder file and call `relate` directly, because ffmpeg is
  not faked. `tests/test_check.py` covers the type table and the mixed-type
  errors. `tests/test_format.py` checks `people leftof bus@0.5` formats as
  `(people leftof bus) @ 0.5`.
- Examples. A stanza in `examples/tour.monty` after `"bus" in photo`, and a
  temporal stanza in `examples/street.monty` with `vid.find("person") during
  vid.find("bus")`. Both must pass `monty fmt` and `monty lint`.

## Sources

- Allen,
  [Maintaining Knowledge about Temporal Intervals](https://doi.org/10.1145/182.358434)
  (Communications of the ACM, 1983). The thirteen interval relations that
  `before`, `after`, `during` and `overlaps` group.
- Balbiani, Condotta and Fariñas del Cerro,
  [A Model for Reasoning about Bidimensional Temporal Relations](https://dblp.org/rec/conf/kr/BalbianiCC98.html)
  (KR 1998). The rectangle algebra, Allen relations on each axis of a box.
- Randell, Cui and Cohn,
  [A Spatial Logic Based on Regions and Connection](https://dblp.org/rec/conf/kr/RandellCC92.html)
  (KR 1992). RCC-8, the source of `overlaps` and `inside`.
- Pearl,
  [Probabilistic Reasoning in Intelligent Systems](https://www.sciencedirect.com/book/9780080514895/probabilistic-reasoning-in-intelligent-systems)
  (Morgan Kaufmann, 1988). The noisy-OR gate used to combine matches.
- Surís, Menon and Vondrick,
  [ViperGPT: Visual Inference via Python Execution for Reasoning](https://arxiv.org/abs/2303.08128)
  (2023), and Gupta and Kembhavi,
  [Visual Programming: Compositional visual reasoning without training](https://arxiv.org/abs/2211.11559)
  (2023). Relation queries expressed as programs over detections.
- Krishna et al.,
  [Visual Genome](https://arxiv.org/abs/1602.07332) (2017). The relationship
  vocabulary that the ten words are drawn from.
- Griswold, Poage and Polonsky,
  [The SNOBOL4 Programming Language](https://www.snobol4.org/) (1971).
  Patterns as values in their own right, the model for the future `find` patterns.
