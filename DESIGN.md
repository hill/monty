# Media in Monty

> Status: design direction, not a description of everything implemented today.

Monty is a language for finding out how something works from evidence. A lot of
evidence is a picture, a recording or a document. This note asks what a language
should look like when those are ordinary values rather than opaque files passed
between libraries.

The goal is not to put every AI model behind special syntax. The goal is to give
media stable semantics that the parser, type checker, evaluator, editor and
runtime can all understand.

This document defines what Monty should do, what it should not do, where the
language boundary belongs, and how typed model output should work.

## The thesis

Modern languages understand the structure of text. A string can be searched,
sliced, compared, interpolated, transformed and printed without each program
designing its own representation.

Media should have the same status:

```monty
let photo = image("street.jpg")
let call = audio("meeting.m4a")
let film = video("interview.mp4")

photo.find("traffic sign")
call[10s:45s]
film.find("the explanation of the pricing model")
```

A media-native language understands that:

- an image has spatial extent;
- audio and video have temporal extent;
- a region is a view into an image;
- a clip is a view into a timeline;
- a transcript is aligned with source time;
- derived media has a relationship to its source;
- media operations may be expensive, lazy or model-backed;
- perceptual operations may be uncertain;
- structured model output must be validated before it becomes a typed value.

These are not incidental library details. They affect typing, evaluation,
optimization, diagnostics, tooling and program meaning.

## What “first class” means

A type is not first class merely because a library defines a class for it.
Media is first class when the language and runtime preserve its semantics across
ordinary expressions.

Monty SHOULD make it possible to:

- bind media to variables and pass it to functions;
- slice media without immediately copying or transcoding it;
- retain source coordinates and timestamps through transformations;
- search media and receive typed regions, clips, tracks or transcript spans;
- compose compatible media values;
- inspect dimensions, duration, encoding and provenance;
- validate media constraints in function signatures;
- defer expensive work until a result is needed;
- cache equivalent work by source content and operation;
- statically distinguish media, selections, evidence and materialized output;
- preview media values and selections in development tools.

For example, this should create a cheap view, not eagerly write a new file:

```monty
let excerpt = video("interview.mp4")[10m:12m]
```

The runtime should only decode or render the excerpt when an operation requires
pixels, samples or an exported file.

## The language-versus-library test

An operation belongs in the language or its standard protocols when several of
the following are true:

1. **The type checker needs to reason about it.**  
   Spatial regions, time ranges, schemas, source alignment and uncertain
   evidence affect whether a program is valid.

2. **It changes evaluation strategy.**  
   Media should be lazy, streamed, batched, cached and fused. A compiler can
   avoid decoding an entire video when only the first matching clip is needed.

3. **It must compose across providers.**  
   `find`, `text`, `frames`, `transcribe`, `align` and `extract` should have
   stable result types even when different models implement them.

4. **It carries information ordinary values lose.**  
   A crop should know its source box. A transcript span should know its source
   time. A generated result should know the operation and model that produced it.

5. **Tooling benefits from understanding it.**  
   An editor can preview a region, play a clip, display a waveform, inspect a
   schema or explain why a model operation will run.

6. **Safety or cost must be visible.**  
   The runtime may need file permissions, network permissions, model budgets,
   cancellation and explicit materialization boundaries.

An operation should usually remain a library feature when:

- it is a domain-specific algorithm expressible with existing media types;
- it introduces vocabulary for one industry or dataset;
- it is one model vendor's API;
- it is a codec or file-format implementation;
- it does not require new typing or evaluation semantics;
- it can be implemented as an ordinary function without losing provenance,
  laziness or interoperability.

The language should define the algebra. Libraries should supply the vocabulary
and implementations.

SQL defines rows, columns, filtering, grouping and joins; it does not define
every business category. Likewise, Monty should define images, regions,
timelines, selections, alignment, transformation and extraction. It should not
define every object that can appear in an image.

## What Monty SHOULD provide

### 1. A small set of semantic media types

The core should converge on types such as:

```text
Image       Region      Mask
Audio       Transcript  Utterance
Video       Clip        Frame       Track
Document    Page        Layout
Stream
```

Not every type must exist immediately. The important property is that selections
are media values themselves. A `Region` should behave like an image view, and a
`Clip` should behave like a video view.

### 2. Spatial and temporal values

Coordinates, durations, timestamps, boxes and ranges should not be anonymous
lists of numbers.

```monty
let face: Region = photo.find("face")[0]
let answer: Clip = interview[12m10s:13m02s]
```

Transformations should preserve mappings back to source coordinates and time.

### 3. A small, regular method family

Common verbs should work consistently across modalities where they make sense:

```text
find       text        describe     ask
slice      split       align        track
transform  compose     compare      export
```

The language should prefer a few composable protocols over hundreds of magical
properties.

### 4. Open semantic vocabulary

The entities of the world are data, not syntax:

```monty
img.find("traffic sign")
img.find(query_from_user)
img.classify(product_categories)
```

Monty should not need compiler releases to learn about a new product category,
animal, document type or visual concept.

### 5. Lazy, source-preserving evaluation

Media expressions should construct plans when possible. The runtime can then:

- decode only the required ranges;
- fuse adjacent transforms;
- batch model calls;
- share embeddings and detections;
- stop after `first`;
- cache materialized results;
- choose local or remote providers;
- retain a derivation graph.

### 6. Explicit materialization

Viewing and exporting are effects:

```monty
let clip = video("talk.mp4").find("pricing")[0]
clip.play()
clip.export("pricing.mp4")
```

Creating `clip` should not silently create files. Export should make encoding,
quality and destination decisions visible.

### 7. Provider-independent operations

Programs should ask for capabilities, not model brands:

```monty
photo.text()
photo.find("mug")
photo.extract<Receipt>()
```

Deployment configuration may choose Apple Vision, YOLO, an LLM, a hosted API or
a future implementation. Provider identity and version remain available through
provenance.

### 8. Structured output as a central feature

Free-form model text is a poor boundary between a typed program and a model.
Monty should make schema-constrained extraction one of its strongest features.

## What Monty SHOULD NOT do

### 1. It should not encode the world's ontology

Monty should not add built-in cases for `car`, `dog`, `receipt`, `happy`,
`professional`, `blurry` and every future concept.

Intrinsic properties such as `width` and `duration` can be stable members.
Open-ended interpretation should use explicit operations and data:

```monty
img.find("damaged traffic sign")
img.quality("blur")
img.score("suitable for a product listing")
```

### 2. It should not put model names in the grammar

There should not be special syntax for individual commercial APIs or model
families. Models are provider implementations selected by configuration.

### 3. It should not make every model call look like cheap property access

`img.width` is cheap and intrinsic. “Does this look professional?” may invoke a
large model. Expensive or subjective analysis should look like an operation:

```monty
img.score("looks professional")
```

The editor and runtime should be able to explain expected work.

### 4. It should not pretend confidence is probability

A detector score, language-model token likelihood and calibrated probability
are not interchangeable. Monty should never manufacture `Dist[T]` merely to
make an uncertain-looking API.

### 5. It should not force uncertainty onto deterministic transforms

Cropping, slicing, resizing, decoding and hashing do not need probabilistic
types. Neither does a generated image merely because a model produced it.

### 6. It should not silently discard information

Operations should not silently:

- detach a region from its source;
- detach words from timestamps;
- coerce malformed fields into plausible values;
- transcode media at an unspecified quality;
- collapse alternatives into one answer;
- turn uncalibrated scores into booleans.

### 7. It should not become a model orchestration DSL

Monty should describe programs over media, not provider graphs full of retry,
HTTP and prompt plumbing. Provider orchestration belongs beneath stable language
semantics or in libraries.

### 8. It should not replace general-purpose libraries

Codecs, image filters, statistical algorithms, domain taxonomies and vendor
clients can remain libraries. Monty should make those libraries compose around
shared media types.

## Uncertainty: when is a probabilistic type honest?

Uncertainty is important because media perception is not exact, but not every
model output should be `Dist[T]`.

The return type should describe the semantics of the operation, not the
implementation technique.

### Appropriate probabilistic results

`Dist[T]` is appropriate when the runtime can represent a meaningful
distribution over values:

```monty
image.count("car")       # Dist[num]
"car" in image           # Dist[bool]
```

This requires more than a raw score. Ideally the distribution is calibrated,
its assumptions are documented, and its provenance is available.

### Ranked or scored results

Some model operations naturally return candidates rather than probabilities:

```text
Candidates[T]
Scores[Label]
```

A similarity score should remain a score unless it has a justified
probabilistic interpretation.

### Perceptual observations

Detection and transcription may need values that combine a result with evidence
and provenance:

```text
Observation[T]
```

An observation might contain:

```monty
{
  value: T,
  score: num?,
  model: str,
  source: Media,
  span: Region | Clip?,
  warnings: list[str]
}
```

The score is metadata, not automatically a probability.

### Generated values

Generated text, images, audio and video should be typed as their media value plus
provenance. They are not distributions merely because generation sampled tokens
or pixels.

### Structured extraction

LLM extraction should return validated typed data with explicit missing fields,
alternatives or validation errors. It should not necessarily return
`Dist[Record]`.

The rule is:

> Use `Dist[T]` when Monty can defend a distribution over `T`. Otherwise expose
> the actual semantics: a value, score, candidate set, observation or extraction
> result.

## Schema-directed model output

Monty currently demonstrates schema extraction with a record literal:

```monty
let receipt = img.ask({total: "num", vendor: "str"})
```

The checker derives a record type, the runtime converts the record to JSON
Schema, and missing or malformed fields become `missing`.

This proves the idea, but strings such as `"num"` are a temporary schema
language inside the real type system. Monty should eventually use Monty types
directly.

### Named schema types

```monty
type LineItem = {
  description: str,
  quantity: num,
  unit_price: num,
  total: num
}

type Receipt = {
  vendor: str,
  date: str?,
  currency: str?,
  total: num,
  items: list[LineItem]
}
```

The compiler should be able to translate `Receipt` into the provider's schema
format and validate the response back into a Monty value.

### Infer the schema from static context

The model should not infer the program's type from a prompt. The compiler should
infer the requested schema from an expected Monty type.

An assignment annotation supplies that context:

```monty
let receipt: Receipt = image("receipt.jpg").extract()
```

This means:

1. the checker sees that `extract()` is expected to produce `Receipt`;
2. it derives a machine schema from `Receipt`;
3. the provider is called with that schema;
4. the response is parsed and validated;
5. only a valid `Receipt` enters the program.

A function return type can provide the same context:

```monty
fn read_receipt(img: Image) -> Receipt {
  return img.extract()
}
```

So can a typed argument:

```monty
save_receipt(img.extract())
```

if `save_receipt` accepts a `Receipt`.

When no expected type exists, the program should state one:

```monty
let receipt = img.extract<Receipt>()
```

Contextual inference removes duplicated schema declarations without asking an
LLM to invent a type.

### Questions and schemas should compose

Extraction may need instructions in addition to a type:

```monty
let receipt: Receipt = img.extract(
  "Read the final charged amounts, not crossed-out amounts."
)
```

The type defines the output contract. The instruction provides task-specific
guidance. The model is not allowed to change the result shape.

### Structural schemas should also be possible

For one-off extraction, an inline type expression may be enough:

```monty
let result = img.extract<{
  title: str,
  authors: list[str],
  published: str?
}>()
```

These are types, not strings describing types.

### Optionality must be meaningful

```monty
type Receipt = {
  vendor: str,
  tax: num?,
  total: num
}
```

- A missing `tax` is valid and becomes `missing`.
- A missing required `total` is a failed extraction.
- A string in `total` must not silently become `0`.
- Coercion, if offered, should be explicit and recorded.

### Validation should be layered

Types can eventually carry constraints:

```monty
type Receipt = {
  vendor: str,
  total: num where total >= 0,
  currency: one_of("USD", "AUD", "EUR"),
  items: list[LineItem]
}
```

Validation occurs after model generation and before the value enters ordinary
typed code. A provider may retry internally, but retries and failures belong in
the extraction provenance.

### Extraction needs an explicit failure model

Monty should choose one clear design rather than silently returning damaged
records. Two plausible forms are:

```text
Extraction[T]
```

with value, issues and provenance, or a result type:

```text
Result[T, ExtractionError]
```

Optional fields solve absence inside a valid record. They do not solve failure
to produce a valid record at all.

### Evidence may be field-specific

One confidence number for a large record is often misleading. If evidence is
available, it should attach to individual fields or source spans:

```monty
receipt.total.source      # region containing the amount
receipt.total.evidence    # optional calibrated evidence
receipt.vendor.source
```

This suggests that extracted values may carry transparent annotations while
still behaving as their underlying type. The exact design requires care; normal
record access must not hide validation failures or fabricate probabilities.

## Types as model interfaces

A Monty type can become a common interface across:

- JSON Schema constrained generation;
- tool/function calling;
- grammar-constrained local models;
- OCR plus deterministic parsing;
- specialized document models;
- human review.

That makes schema types more than convenience syntax. They are the contract
between uncertain media interpretation and deterministic application code.

The compiler can also use the contract to:

- generate provider schemas;
- reject unsupported recursive or constrained types;
- produce editor previews;
- generate test fixtures;
- cache by schema identity;
- compare model providers on the same task;
- record which fields failed validation;
- permit an LLM agent to construct safe extraction programs.

## A practical boundary for Monty

Monty's core should be:

> A typed algebra for selecting, transforming, composing and interpreting media
> while preserving space, time, source, schema and honest uncertainty.

The core should remain small. Its power should come from stable semantics that
libraries and providers can extend.

### Language and standard protocols

- media and selection types;
- spatial and temporal slicing;
- source-preserving views;
- schema and contextual type inference;
- lazy evaluation and materialization;
- capability dispatch;
- honest uncertainty and evidence boundaries;
- provenance;
- diagnostics and resource controls.

### Libraries and providers

- codecs and file formats;
- model implementations;
- domain-specific labels and ontologies;
- image filters and effects;
- business document schemas;
- industry-specific validation;
- hosted API clients;
- publishing integrations.

## Decision checklist

Before adding a feature to Monty syntax or the standard media protocols, ask:

1. Does this represent a general property of media programs?
2. Does the type checker need to understand it?
3. Does it require laziness, fusion, streaming or source preservation?
4. Can multiple providers implement one stable semantic contract?
5. Would a library implementation lose information or safety?
6. Is the operation's cost or uncertainty visible?
7. Does it compose across more than one narrow domain?
8. Can it be explained without naming a particular model?

If most answers are no, it should be a library.

## Design notes with sources

Each note states the rule, shows the code, and lists where the idea comes
from.

- [Estimates](docs/estimates.md), `a to b` as a stated 90% interval.
- [Spatial and temporal relations](docs/proposals/spatial.md), evidence from geometry.
- [Pixels](docs/pixels.md), the exact layer under the perceptual one.
- [Cell identity](docs/proposals/identity.md), content-addressed cells and a result cache.
- [Errors and missing](docs/errors.md), absence, uncertainty and failure kept apart.
- [Pattern matching](docs/patterns.md), shapes, bindings and exhaustiveness.
- [Schemas](docs/schemas.md), types as schemas, one door for untyped data.
- [Doc comments and modules](docs/comments.md), checkable docs, explicit imports.
- [Guardrails](docs/guardrails.md), mistakes the language refuses to express.
- [Inline evaluation](docs/eval.md), one-liners with self-importing packages.
- [The web package](docs/web.md), HTTP, SSE and websockets written in monty.
- [near](docs/near.md), `~` measures similarity, `near` judges closeness.

## Direction

Monty should not be “Python with shorter model calls.” It should make media
programs possible to state, check and optimize in ways that ordinary libraries
cannot reliably recover after the fact.

Its strongest ideas fit together:

- media values preserve spatial and temporal structure;
- model-backed interpretation produces typed, inspectable results;
- schemas turn LLM output into validated program data;
- uncertainty is represented when it is semantically honest;
- provenance connects every interpretation and transformation to its source;
- lazy execution makes expressive programs practical.

That combination is what can justify a language.
