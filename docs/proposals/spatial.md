# Spatial and temporal relations

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Not implemented.

> Because a region has known coordinates and extent, the language can answer
> questions such as "left of" without calling a model. The result must still
> preserve the evidence from the underlying detections.

`photo.find("person")` returns regions with bounding boxes and detection
evidence. Today your code can filter those regions with `@` and crop them with
`photo[r]`, and nothing more. You cannot ask whether a person stands to the
left of a bus, whether a label sits inside a bottle, or whether one clip
occurred during another without writing manual arithmetic against the extent
fields from `docs/pixels.md`. This proposal adds relation operators directly to
the language. They read like natural queries while keeping the evidence from
every detection that participates.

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
| `leftof` | `Region` | The entire box lies to the left of the other box |
| `rightof` | `Region` | The entire box lies to the right of the other box |
| `above` | `Region` | The entire box lies above the other box |
| `below` | `Region` | The entire box lies below the other box |
| `overlaps` | `Region`, `Clip` | The boxes or time spans share interior area or time |
| `inside` | `Region` | The box lies within the other box |
| `near` | `Region` | The gap between the boxes is small relative to their size |
| `before` | `Clip` | The span ends before the other span starts |
| `after` | `Clip` | The span starts after the other span ends |
| `during` | `Clip` | The span lies within the other span |

All ten operators sit at comparison precedence alongside `in`. As a result,
`people leftof buses @ 0.5` parses as `(people leftof buses) @ 0.5`, and
`a leftof b and c above d` requires no parentheses. All ten words would become
reserved keywords, which is a breaking change for any program that currently
uses one of them as a variable or function name.

## Shapes and types

| Left | Right | Result |
|---|---|---|
| `Region` | `Region` | `Dist[bool]` |
| `list[Region]` | `Region` | `list[Region]` |
| `Region` | `list[Region]` | `list[Region]` |
| `list[Region]` | `list[Region]` | `list[Region]` |

The same four operand shapes apply to `Clip`. When the result is a list, it
contains every item from the left operand that satisfies the relation with at
least one item from the right operand, preserving the original order. You can
therefore filter the list with `@`, and the notebook can render it as an
overlay on the source image.

Mixing `Region` and `Clip` is a type error. Using a temporal operator on
regions or a spatial operator on clips is also a type error, with a hint that
suggests the matching operator. `overlaps` determines its meaning from the type
of its operands. Applying any of the nine directional operators to a plain
`Image` or `Video` produces an error with the hint "use find()", because those
operators work on detections rather than whole media files. `near` is the only
exception: on operands other than two regions, it already performs pixel
comparison as described in `docs/pixels.md`. This proposal adds only the
region-to-region case.

Because comparing two items produces a `Dist[bool]`, writing `if a near b { }`
triggers the standard "branching on a distribution" error. You resolve that
error with `@` or `p()`.

## Geometry

The directional operators apply Allen's interval relations to the `x` and `y`
projections of each bounding box (the rectangle algebra). `leftof` holds when
the `x` interval of `a` lies entirely before the `x` interval of `b`. `above`
holds when the `y` interval of `a` lies entirely before the `y` interval of `b`.
Because image coordinates increase downward, `above` corresponds to smaller `y`
values.

`overlaps` and `inside` group relations from RCC-8. `overlaps` holds when two
boxes are neither disconnected nor merely touching, which means that they share
interior area on both axes. `inside` holds when `a` is a tangential proper part
of `b`, a non-tangential proper part of `b`, or equal to `b`—in other words,
both the `x` and `y` intervals of `a` lie within those of `b`.

For clips, the same interval relations apply to `(start, end)` measured in
seconds. `before` and `after` match Allen's `before` and `after` relations.
`during` groups Allen's `during`, `starts`, `finishes` and `equals` relations.
`overlaps` matches any shared interior duration.

`near` is a design heuristic rather than a strict geometric boundary. It holds
when the gap between the nearest edges of two boxes is smaller than half the
longer side of the larger box. This rule scales naturally, behaving the same on
a thumbnail and on a 4K frame. It takes no tolerance argument because an
operator that accepts parameters should be a function instead. If your code
needs an exact pixel distance, you can compute it from `r.x`, `r.y`, `r.width`
and `r.height`, which `docs/pixels.md` exposes.

Because `near` already exists at comparison precedence for numbers, durations,
colours and images (see `docs/near.md`), the region-to-region rule simply
extends that existing operator. It uses the same type-based dispatch that `in`
and `overlaps` use.

## Evidence

When comparing two single detections, the result combines geometry with both
detections' evidence. Geometry is exact: the boxes either satisfy the relation
or they do not. Evidence is the product of two Bernoulli distributions,
computed over the two memoised sample vectors (`_detection_evidence` at
`monty/media.py:204-215`). A region that appears twice in an expression
therefore stays correlated with itself, matching how distributions behave
elsewhere in Monty.

```text
p(a leftof b) = geometry(a, b) * p(a) * p(b)
```

When the result is a list, each retained region is a copy of the left item with
its confidence multiplied by the probability that at least one matching right
item is real. This is a noisy-OR combination across the matching detections:

```text
conf' = conf(a) * (1 - product(1 - conf(b)) for matching b)
```

A region never matches itself (checked by file path and bounding box). That
ensures `people near people` finds pairs of different people.

This design treats detector scores as probabilities. `DESIGN.md` warns against
that assumption, and the warning still applies. This proposal keeps the
trade-off explicit rather than hiding it: the `in` operator already uses the
same assumption with the same noisy-OR formula (`monty/media.py:281-290`), the
provenance chips display which model generated each score, and score
calibration remains a provider responsibility that belongs in the evidence type
once calibration is implemented.

## Rules

1. A relation operator SHOULD NOT call a model. It reads only the boxes and
   timestamps that `find` already produced and cached.
2. A relation operator SHOULD NOT accept a tolerance or any other argument.
   Fixed meanings keep the operators composable and easy to read.
3. A relation operator SHOULD preserve source information. Returned regions keep
   their file path, bounding box, label and provenance. Calls such as
   `photo[r]` and `r.text()` therefore continue to work.
4. The type checker SHOULD NOT widen `Clip` to `Video` in the result of a
   relation, unlike slicing today. The detection evidence must stay attached.
5. Evidence attributes SHOULD stay closed. Accessing `r.label` or `r.conf` is a
   static error that points to this proposal, which does not expose them.
   Spatial extent is separate and is already covered by `docs/pixels.md`: every
   view, whether detected or not, exposes `x`, `y`, `width` and `height`.

Evaluated against the `DESIGN.md` decision checklist, these relations are a
general property of media programs. The type checker needs to know about them
to prevent branching directly on uncertain evidence. They preserve source
information and provenance, and they work across both images and video. A
library could compute the geometry, but it could not stop a program from
treating a detection result as a plain boolean.

## Future

Spatio-temporal queries—such as "a person left of a bus while the bus is
stopped"—need two capabilities that the runtime currently discards.
`MVideo.m_find` (`monty/media.py:683-702`) retains only the highest confidence
for each run of frames and drops the per-frame regions. `m_frames`
(`monty/media.py:664-678`) returns bare images without timestamps. Once a clip
retains its per-frame regions, the same relation operators will apply frame by
frame.

Beyond that, Monty could support pattern values similar to SNOBOL. `find` would
accept a relation pattern such as `photo.find("person" leftof "car")`, asking
the detector for both labels and relating their boxes automatically. At that
point, Monty would become a full spatial query language rather than a language
that only includes spatial operators.

## Proposed implementation

- `monty/lexer.py`: add `SPATIAL` and `TEMPORAL` frozensets and include both in
  `KEYWORDS`.
- `monty/parser.py`: update the comparison loop (line 223) to accept the ten
  new keywords.
- `monty/format.py`: add all ten keywords to `PRECEDENCE` at the comparison
  level.
- `monty/relations.py` (new, pure): implement `interval(a1, a2, b1, b2, op)`
  for Allen relations on one axis, `box_relation(a, b, op)`, `gap(a, b)` for
  the distance between nearest edges, `clip_relation(a, b, op)`, and
  `relate(op, left, right, line)` to handle all four operand shapes and build
  the results.
- `monty/media.py`: add `Region.with_conf(conf)` and `Clip.with_conf(conf)` to
  copy a detection with a new confidence and the existing `via` field. Because
  `Clip.__init__` resolves a provider to populate `via`, this helper must reuse
  the existing evidence rather than resolving the provider again.
- `monty/check.py`: update `Checker.binary` (line 401) to dispatch the ten
  keywords to a `relation` rule that unwraps lists, verifies `Region` or `Clip`
  operands, checks that the operator matches the type, and returns either
  `Dist[bool]` or the list type.
- `monty/interp.py`: update `binary` (line 114) to call `relations.relate`.
- `monty/lsp.py` and the TextMate grammar: add keyword and hover entries.
- Tests: add `tests/test_relations.py` using the two boxes returned by the fake
  detector: `[10, 20, 110, 220]` at 0.9 and `[200, 40, 320, 260]` at 0.6. Box A
  lies left of box B, they do not overlap, neither lies above the other, and
  they are near each other. Pure unit tests should cover every operator on both
  axes, including touching and equal intervals. Language tests should verify
  that `h[0] leftof h[1]` has a probability near 0.54, that the list form
  retains one region at 0.54, that `h near h` excludes self-matches, and that
  the result renders as an image overlay. Clip tests should construct `Clip`
  objects with a placeholder file and call `relate` directly because ffmpeg is
  not faked in tests. Add type-table and mixed-type error tests to
  `tests/test_check.py`. Add a formatting test to `tests/test_format.py` that
  checks `people leftof bus@0.5` formats as `(people leftof bus) @ 0.5`.
- Examples: add a spatial stanza to `examples/tour.monty` after
  `"bus" in photo`, and add a temporal stanza to `examples/street.monty` using
  `vid.find("person") during vid.find("bus")`. Both files must pass `monty fmt`
  and `monty lint`.

## Sources

- Allen,
  [Maintaining Knowledge about Temporal Intervals](https://doi.org/10.1145/182.358434)
  (Communications of the ACM, 1983). The thirteen interval relations grouped by
  `before`, `after`, `during` and `overlaps`.
- Balbiani, Condotta and Fariñas del Cerro,
  [A Model for Reasoning about Bidimensional Temporal Relations](https://dblp.org/rec/conf/kr/BalbianiCC98.html)
  (KR 1998). The rectangle algebra that applies Allen relations to each axis
  of a bounding box.
- Randell, Cui and Cohn,
  [A Spatial Logic Based on Regions and Connection](https://dblp.org/rec/conf/kr/RandellCC92.html)
  (KR 1992). RCC-8, the basis for `overlaps` and `inside`.
- Pearl,
  [Probabilistic Reasoning in Intelligent Systems](https://www.sciencedirect.com/book/9780080514895/probabilistic-reasoning-in-intelligent-systems)
  (Morgan Kaufmann, 1988). The noisy-OR gate used to combine multiple matches.
- Surís, Menon and Vondrick,
  [ViperGPT: Visual Inference via Python Execution for Reasoning](https://arxiv.org/abs/2303.08128)
  (2023), and Gupta and Kembhavi,
  [Visual Programming: Compositional visual reasoning without training](https://arxiv.org/abs/2211.11559)
  (2023). Expressing relation queries as programs over object detections.
- Krishna et al.,
  [Visual Genome](https://arxiv.org/abs/1602.07332) (2017). The relationship
  vocabulary that inspired these ten operators.
- Griswold, Poage and Polonsky,
  [The SNOBOL4 Programming Language](https://www.snobol4.org/) (1971).
  Patterns as first-class values, which inspire the future `find` patterns.
