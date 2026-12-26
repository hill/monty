# Demonstrations

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Demos 1, 2, 5 and 7 rest on features that have shipped
> (estimates, pattern matching, schemas and the error model) and run
> today. Demos 3, 4 and 6 rest on the notes still in this folder.

Two notes in this folder, spatial relations and cell identity, each
argue for one feature, and the notes that have moved up to `docs/`
argued for the rest. This note puts them together, because the case for
a feature is easiest to see beside the features it composes with, and
because writing the programs is the cheapest way to find where the
designs rub.

Every program below is hand-written against the notes and hand-checked.
The outputs are sketched, not captured. Where a demo depends on something
no note covers, it says so.

| Demo | Notes it uses |
|---|---|
| 1. Will the GPU budget hold | `estimates.md` |
| 2. Two doors into one type | `schemas.md`, `patterns.md`, `errors.md` |
| 3. Someone near the forklift | `spatial.md` |
| 4. While the gate was open | `spatial.md` (temporal half) |
| 5. A stated price meets a counted shelf | `estimates.md`, `schemas.md` |
| 6. A notebook that keeps its outputs | `identity.md`, `notebook.md` |
| 7. Three mechanisms, one screen | `errors.md` |

## 1. Will the GPU budget hold

No media, no models. This is monty as a calculator for people who think in
intervals, which is the whole argument of `estimates.md`.

```monty
# Next month's perception bill, as four things nobody knows exactly.
let clips   = 8000 to 15000   # clips arriving
let frames  = 4 to 12         # frames sampled per clip
let secs    = 0.4 to 1.1      # VLM seconds per frame
let hourly  = 1.20 to 3.40    # dollars per GPU hour

let cost = clips * frames * secs / 3600 * hourly

mean(cost)
p(cost > 60)
p(cost > 60 | secs > 0.8)
hist(cost)
```

```text
33.51
0.10
0.31
<histogram of cost, 2000 samples>
```

Three things are doing work here.

`20 to 40` is a 90% interval and lognormal by default, so `clips` never
samples negative and the spread lands on the high side where estimates
actually land. `a to b` is notation rather than `estimate(a, b)` because
the point is that an analyst writes the interval they mean.

`p(cost > 60 | secs > 0.8)` is the question you actually want answered:
not "how likely is an overrun" but "how likely is an overrun if the model
turns out to be slow". The pipe conditions the shared sample vector, so
the answer stays correlated with everything else.

`cost - cost` is exactly 0, because one `Dist` is one sample vector. That
is the property spreadsheets do not have and the reason people who have
been burned by Monte Carlo in Excel care.

## 2. Two doors into one type

Receipts arrive two ways: photographed at the till, and exported as JSON by
the vendor's system. `schemas.md` says both enter through the same type.

```monty
type Currency = "USD" or "AUD" or "EUR"

type LineItem = {
  description: str,
  quantity: num where it >= 1,
  unit: num where it >= 0,
}

type Receipt = {
  vendor: str,
  currency: Currency = "AUD",
  total: num where it >= 0,
  tax: num?,
  items: LineItem[],
}
```

The type is the schema. It drives the model, it validates the file, and it
is the parameter type of everything downstream. There is no second
description of the same shape.

### Door one, the photo

```monty
let photo = image("inbox/0441.jpg")
let scanned: Receipt = photo.ask("Read the final charged amounts.")
```

The annotation is the schema. The provider sees `currency` as an enum of
three strings, `quantity` as a number with a minimum, `tax` as optional and
everything else as required. A provider that supports constrained decoding
shapes generation with it; one that does not gets it in the prompt and its
reply goes through the same validation.

A reply that does not fit stops the cell:

```text
error (line 18): reply is not a Receipt
  items[2].quantity: 0 fails quantity >= 1
  total: missing
  currency: "GBP" is not "USD", "AUD" or "EUR"
```

Compare what happens today. `ask` marks every field optional
(`monty/methods.py:341-354`) and `_schema_from_record` (`monty/media.py:49-59`) turns
a malformed number into `missing` and anything at all into a `str`. So
today this receipt is *valid*, with `total == missing` and
`currency == "GBP"`, and the error surfaces three functions later as a bad
sum. That gap is named in `errors.md`, "Known gaps", and this is the demo
that closes it.

### Door two, the export

A file is not a cell-stopping failure; a batch importer wants to report and
carry on. That is the `validate` form.

```monty
for path in files("exports/*.json") {
  let receipt, issues = json(path) as Receipt
  if receipt == missing {
    print(path, "rejected,", len(issues), "issues")
    for i in issues { print("   ", i.path, i.message) }
  } else {
    post(receipt)
  }
}
```

```text
exports/0093.json rejected, 2 issues
    items[0].unit  -4 fails unit >= 0
    vendor  missing
```

`match` arms are tried in order and the checker proves the set is
exhaustive, so there is no path where a rejected export quietly reaches
`post`.

### Routing, which is where `match` earns it

```monty
fn route(r: Receipt) -> str {
  return match r {
    {tax: missing, total: t} if t > 300 => "no-tax-review"
    {vendor: "ACME", total: t} if t > 10000 => "acme-large"
    {currency: "USD"} => "fx-desk"
    _ => "auto"
  }
}
```

Written with `if`, `r.tax != missing` narrows the field in place
(`monty/check.py:1214-1235`), one field per condition. `match` narrows
every field an arm names at once. Record patterns are
open, so when the vendor adds a `loyalty_id` field next quarter, `route`
keeps compiling.

`r.tax ?? 0` is the other half. `errors.md` wants a default operator with a
lazy right side, so `r.tax ?? photo.ask("what was the tax?")` costs nothing
on the receipts that already had a tax line.

## 3. Someone near the forklift

`spatial.md` turns boxes into a query language. This is the demo where the
result is a decision someone acts on.

```monty
let frame    = image("site/bay-03.jpg")
let people   = frame.find("person")
let trucks   = frame.find("forklift")
let vests    = frame.find("high-visibility vest")

# Regions that are close to a truck, kept only if the evidence clears 0.9.
let exposed = (people near trucks) @ 0.9

for p in exposed {
  # A vest is worn when its box lies inside the person's box.
  if len((vests inside p) @ 0.6) == 0 {
    print("unvested worker near plant:", p)
  }
}
```

```text
unvested worker near plant: <person 612,180 704,430> ~ bernoulli(0.91) via yolo-world
```

Four points.

Relations call no model. `near`, `inside` and the other eight read boxes
`find` already produced and cached, so this whole program is one detection
pass and some arithmetic.

`near` takes no tolerance. The gap must be smaller than half the longer
side of the larger box, which is scale-relative, so the rule reads the same
on a thumbnail and a 4K frame. An operator with a tolerance argument is a
function, and the note says so.

The evidence survives the geometry. A pair is a `Dist[bool]`:

```monty
p(people[0] leftof trucks[0])
```

```text
0.54
```

That is geometry `1.0` times the person's `0.9` times the truck's `0.6`.
The list form uses a noisy-OR across matches instead. Either way the number
you branch on remembers that two detectors had to be right.

And a region is still an image, so `frame[p].text()` reads the hard hat
sticker inside the detection you just flagged.

## 4. While the gate was open

The same ten words on clips instead of boxes, with Allen's relations on
`(start, end)`.

```monty
let vid = video("cams/bay-03.mp4")

let walking = vid.find("person", every: 1s)
let moving  = vid.find("forklift", every: 1s)
let gate    = vid.find("open roller door", every: 2s)

for clip in (walking during moving) @ 0.8 { print("shared floor:", clip) }
for clip in (walking after gate) @ 0.7  { print("entered after open:", clip) }
```

```text
shared floor: <person 00:41-00:58> ~ bernoulli(0.83) via yolo-world
entered after open: <person 01:12-01:26> ~ bernoulli(0.78) via yolo-world
```

What this demo cannot do is the question everyone asks next: *a person left
of the forklift while the forklift is moving*. `MVideo.m_find`
(`monty/media.py:683-702`) keeps one confidence per run of frames and
throws the per-frame regions away, so there is nothing to relate spatially
inside a clip. `spatial.md` puts that under Future, and it is the single
change that would make the temporal half as useful as the spatial half.

## 5. A stated price meets a counted shelf

The most interesting composition in the folder, because two very different
kinds of uncertainty land in the same type.

```monty
let shelf = image("store/aisle-7.jpg")

let units = shelf.count("bottle")   # measured: a Dist[num] from a detector
let price = 4.50 to 9.00            # stated:   a Dist[num] from an analyst
let value = units * price

mean(value)
p(value > 200)
```

```text
183.40
0.34
```

`estimates.md` is careful about why this is allowed. Monty refuses to
manufacture a distribution out of a detector *score*, because a softmax
output is not a probability. But `count` genuinely is a distribution over
integers, and `4.50 to 9.00` is a distribution the author asserted. Neither
is fabricated, so they multiply honestly.

Then the stocktake sheet arrives and says the aisle holds about thirty:

```monty
let checked = value | observe(units, 30, sd: 3)
mean(checked)
ess(checked)
```

```text
211.80
412
```

The soft evidence reweights the shared samples rather than resampling, so
`checked` stays correlated with `price`. And `ess` is the honest part: 412
of 2000 samples are carrying the answer, which is the warning a hand-rolled
filter never gives you.

## 6. A notebook that keeps its outputs

`identity.md` is the least visible proposal and the one you would feel
every day.

```monty
# %% [markdown] intro
# Aisle 7 stocktake, week 34.

# %% load
let shelf = image("store/aisle-7.jpg")

# %% controls
let cutoff = slider(0, 1, value: 0.8, label: "Confidence")

# %% count
let units = len(shelf.find("bottle") @ cutoff)

# %% report
print(units, "bottles above", cutoff)
```

Reopen the file tomorrow and the header reads:

```text
load      cached   a91f3c0d4e77
controls  cached   6b20e1c8aa14
count     cached   04d9e7f21b30
report    cached   c7e5810bb2af
```

Outputs are on screen with no tick and no execution count, restored from
SQLite by identity, with every recorded file hash rechecked first.

Now edit. Fix a typo in `intro`, rename `count` to `bottles`, drag the
Markdown cell to the bottom: nothing rehashes, because identity is
`sha256(canonical_source, sorted(dependency identities))` and the formatter
prints two cells that mean the same thing the same way. Change `"bottle"`
to `"can"` and exactly two cells go stale.

The reason this matters is the seed. Today it is
`sha256(revision + name)` where `revision` hashes the whole file
(`monty/notebook.py:176-181`), so fixing a typo in the introduction
reshuffles every sample vector and the histogram three cells down moves.
A reader watching a distribution wobble for no reason stops trusting the
distribution.

Cross-notebook sharing falls out for free: two notebooks with the same cell
and the same ancestors hit the same row.

## 7. Three mechanisms, one screen

`errors.md` argues that absence, uncertainty and failure are three things
and deserve three mechanisms. Five lines is enough to show all three.

```monty
let photo = image("inbox/0441.jpg")   # failure: no file, the cell stops
let r: Receipt = photo.ask("...")     # failure: reply is not a Receipt
let tax  = r.tax ?? 0                 # absence: this till prints no tax line
let mugs = photo.count("mug")         # uncertainty: Dist[num]
if (mugs > 0) @ 0.9 { print("mug") }  # and you must say how sure
```

`missing` never means "not sure". A detector that finds nothing returns an
empty list and `"car" in photo` with no car is `bernoulli(0.00)`. The
checker forbids the one place the two could meet, `Dist[T] == missing`.
Failure has no `try`; the notebook cell is the recovery boundary, later
cells go `blocked`, independent cells keep their outputs, and because model
calls are content-addressed a rerun repeats nothing that already worked.

## What writing these surfaced

Four places where the notes rub, found by writing the programs rather than
by reading the designs.

1. **`validate` cannot express its own invariant.** The return type is
   `{value: T?, issues: Issue[]}`, so the `{value: r, issues: []}` arm
   still binds `r` as `T?` and demo 2 needs a `?? blank` that can never
   fire. The dependency between the two fields is real and no pattern in
   `patterns.md` can state it. Either `validate` returns two shapes that
   `match` distinguishes, or the checker learns this one case.

2. **`@` means two things.** On a `Dist[bool]` it collapses to a `bool`; on
   a `Region[]` it filters. Demo 3 uses both in four lines. The types
   disambiguate and both read well, but it is one symbol for a predicate
   and a filter, and nothing in the notes acknowledges that.

3. **Fifteen new reserved words in one release.** `to`, `type`, `as`,
   `where`, `match`, and the ten relations. Each note takes its own
   breaking change in isolation. Together they are a large chunk of English
   removed from the namespace, and `near`, `inside`, `before` and `after`
   are exactly the names a media program reaches for. The release note
   should list them once, not seven times.

4. **A `Dist[num]` does not remember where it came from.** Demo 5 multiplies
   a counted distribution by a stated one and the product is just a
   `Dist[num]`. `estimates.md` rule 2 says the language should not present
   an estimate as a measured interval, but after one multiplication the
   only trace is the provenance chip. If provenance is the answer, it has
   to survive arithmetic, and today it does not.

## Sources

The demos take their designs from the notes beside them and add nothing.
See [`estimates.md`](../estimates.md), [`spatial.md`](spatial.md),
[`patterns.md`](../patterns.md), [`schemas.md`](../schemas.md),
[`errors.md`](../errors.md), [`identity.md`](identity.md) and
[`notebook.md`](../notebook.md) for the papers each borrows from.
