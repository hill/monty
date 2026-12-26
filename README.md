# monty

A statically typed language for working with uncertain data and evidence.
Uncertain values are distributions by default, and the type checker won't let
you branch on one without an explicit confidence threshold. It ships as a
single binary with built-in support for curve fitting, Bayesian inference,
causal graphs, bioinformatics, scientific imaging, media, and web services.

Take a made-up medical test that catches a condition 90% of the time for a
disease affecting 1% of people. What does a positive result actually mean?

```monty
let prevalence = 0.005 to 0.02     # a 90% interval
let sensitivity = 0.85 to 0.95
let false_alarm = 0.03 to 0.07

fn after_positive(prior: Dist[num]) -> Dist[num] {
  let ill = prior * sensitivity
  return ill / (ill + (1 - prior) * false_alarm)
}

let once = after_positive(prevalence)
let twice = after_positive(once)
print("after one positive: ", round(mean(once), 1))
print("after two positives:", round(mean(twice), 1))

if (once > 0.5) @ 0.95 {
  print("tell them")
} else {
  print("test again")
}
```

```text
after one positive:  0.2
after two positives: 0.8
test again
```

Remove `@ 0.95` and the program fails type checking.

## Install

Requires [Rust](https://rustup.rs) and [`just`](https://just.systems).

```sh
just install
monty repl
```

This installs `monty` into `~/.cargo/bin` with the standard library, LSP
server, and notebook built in. Run `monty new survey` to scaffold a project or
`monty guide` for quick examples by topic.

## Tour

The [guide](docs/guide) covers each feature in detail, starting with
[a first program](docs/guide/tour.md).

### Uncertain numbers

Arithmetic propagates uncertainty automatically. Reusing a variable keeps it
correlated with itself (`d - d` is always zero). The `|` operator conditions a
distribution on observed evidence.

```monty
let depth = gauss(10, 2)
let after = depth | observe(depth, 13, sd: 1)
print(round(mean(depth)), round(mean(after)), p(depth - depth == 0))
```

```text
10 12 1
```

See [distributions](docs/guide/distributions.md) and
[statistics](docs/guide/statistics.md).

### Types, units, and tables

Programs are type-checked ahead of execution. External data enters through
`as`, which validates each item and returns any errors alongside the valid
rows.

```monty
type Run = {far: num[m] where it > 0, took: num[s] where it > 0}

let raw = json_text("""[{"far": 12, "took": 4}, {"far": 9, "took": 0}]""")
let runs, issues = raw as Run[]
print(issues[0].path, issues[0].message)

let t = Table(runs)
let speed: num[m/s] = (t.far / t.took).mean()
print(speed)
```

```text
[1].took 0 fails took > 0
3
```

Mismatched units (like adding metres to seconds) are type errors. See
[types](docs/guide/types.md), [units](docs/guide/units.md), and
[tables](docs/guide/tables.md).

### Models and inference

Four packages cover the modelling loop: `solve` integrates differential
equations and solves numerical problems, `fit` estimates parameters from data,
`infer` samples posteriors, and `cause` checks what a causal graph can
identify. All four report when the data can't pin down an answer. In the
example below, `a` and `b` only appear as their product `a * b`:

```monty
use "fit"
use "math"

type Decay = {a: num, b: num, rate: num}

let times = [0, 1, 2, 3, 4, 5, 6, 7]
let counts = [101, 74, 52, 42, 28, 22, 15, 12]

let found = fit.curve(fn(p: Decay, t: num) => p.a * p.b * math.exp(-p.rate * t), times, counts, {a: 10, b: 10, rate: 0.5})
for line in found.trouble { print(line) }
```

```text
the data do not pin down a, b
a, b can change together and leave the fit as it is
```

See [mechanisms](docs/guide/mechanisms.md).

### Services and derives

External dependencies are declared as `service` interfaces and implemented by
`layer` values. Tests swap in fake layers with `provide` without modifying
application code. `@derive` generates boilerplate for HTTP servers/clients,
CLIs, CSV I/O, and SQLite tables directly from types and services.

```monty
type Batch = {id: num, sample: str}

@derive(Http)
service Batches {
  @get("/batches/{id}")
  fn get(id: num) -> Batch
}

layer Held: Batches {
  fn get(id: num) -> Batch => {id: id, sample: "A"}
}

fn label(id: num) -> str => "${id}-${Batches.get(id).sample}"

test "a label has the batch and its sample" {
  provide Held { assert label(7) == "7-A" }
}
```

`Batches.serve(8080)` starts an HTTP server; `Batches.client(url)` produces a
layer backed by a remote one. See [services](docs/guide/services.md) and
[derives](docs/guide/derives.md).

### Images, audio, and video

Image dimensions, pixels, and time ranges are exact values. Model outputs
(OCR, detection, transcription) carry their confidence score and source model.

```monty
let photo = image("examples/bus.jpg")
print(photo.width, photo.height)

for person in photo.find("person") @ 0.5 {
  print(person)
}

let call = audio("examples/call.m4a")
print(call[10s:45s])
```

Run `monty setup` to install the local model worker (requires
[`uv`](https://docs.astral.sh/uv/), runs in an isolated Python process). Video
handling uses `ffmpeg`, and `describe`/`ask` connect to an OpenAI-compatible
model server such as Ollama. See [media](docs/guide/media.md),
[pixels](docs/guide/pixels.md), and [imaging](docs/guide/imaging.md) (for
micrographs and gels).

## Packages

All packages are compiled into the `monty` binary and imported with
`use "<name>"`. Inspect any package's API with `monty doc <name>`.

| Package | Purpose |
|---|---|
| `stats` | Summaries, distributions, hypothesis tests, regression, survival, resampling, clustering |
| `bio` | Sequences, FASTA/FASTQ/BAM/VCF I/O, alignment, genomic intervals, variant calling |
| `imaging` | Scientific image measurement (micrographs, gels, calibrated object counting) |
| `solve` | ODEs, root finding, optimization, quadrature, splines, spectra |
| `fit` | Parameter estimation with intervals and identifiability diagnostics |
| `infer` | Posterior sampling for arbitrary Monty functions, chain diagnostics, model comparison |
| `cause` | Causal graph identifiability and effect estimation |
| `linalg` | Matrices and factorizations |
| `math` | Powers, roots, logs, trigonometry, hyperbolic functions |
| `date` | Validated calendar dates and date arithmetic |
| `plot` | SVG and terminal charts |
| `csv`, `sqlite` | Typed CSV and SQLite row I/O |
| `http` | HTTP server and client with derived routes |
| `web` | HTTP, SSE, and WebSockets written in Monty on top of sockets |
| `sys` | Environment variables, paths, subprocesses, digests |
| `chroma` | Colour spaces from linear light to OKLCH |
| `robot` | Frame-checked poses and time-aligned sensor logs |

See [packages](docs/guide/packages.md) for writing packages and calling C
libraries via FFI.

## Demos

| Demo | Question |
|---|---|
| [enzyme](demos/elucidation/enzyme.mt) | How does puromycin affect an enzyme reaction? |
| [outbreak](demos/elucidation/outbreak.mt) | Does the textbook fit of the 1978 boarding-school flu outbreak hold up? |
| [stones](demos/elucidation/stones.mt) | Simpson's paradox in kidney stone treatment data |
| [variants](demos/genomes/variants.mt) | Calling variants from reads and predicting protein effects |
| [cells](demos/imaging/cells.mt) | Counting cells in a micrograph and measuring threshold sensitivity |
| [poll](demos/apps/poll/main.mt) | Live-updating poll using server-sent events |

More in [`demos`](demos/README.md).

## Tools

- `monty test` runs inline `test` blocks and doc-comment examples.
- `monty lint` type-checks without executing; `monty fmt` applies a single
  canonical format.
- `monty notebook` opens a `.mt` file as a reactive notebook. `monty export`
  builds a standalone HTML file.
- [`editors`](editors/README.md) provides VS Code, Helix, Vim, and Emacs setup.
- `monty mcp` and `monty mentat` expose static analysis for coding agents
  (start at [`llms.txt`](llms.txt)).

See [commands](docs/guide/commands.md) for the full CLI. `www` contains the
website and a WebAssembly playground.

For developing Monty itself, `just build` builds the release binary in
`target/release` and `just test` runs the full suite.
[`docs/rust.md`](docs/rust.md) covers the implementation; the remaining files
in [`docs`](docs) cover design notes and proposals.

## Background

Monty started as an attempt to build the language Linus Lee described in
[Media-native programming languages](https://stream.thesephist.com/updates/1634798898):

> Modern programming languages are very good at handling strings. Not only do
> they have built-in representations of strings in the common string "type",
> they have built-in support (into the language or as standard libraries) for
> searching within strings, comparing them, slicing them, combining them, and
> various other useful operations. As a result, most software we use today all
> expect us to enter text data. They speak the language of "text".
>
> By contrast, modern tools handle images and audio only reluctantly. Images and
> audio are the native I/O types of the human mind, if you will -- it's much
> higher-bandwidth, and much more closer to "the organs" even if they're farther
> from "the metal" of the computer.
>
> What if we could build into programming languages the same capabilities for
> working with rich media, as we've done for strings? What if OCR and speech to
> text, seeking and searching for objects or strings within video, photos, and
> audio, were all as easy as photo.findAll(:car) or audio.transcribe({ lang:
> 'en_us' }), built into your compiler? I think it would usher in a whole new
> age of software tools that let us interact with them in richer, more organic
> ways. If reading text from an image was as easy as reading text out of a
> binary buffer, how many more tools would let us take pictures to capture
> information?
>
> You might say, "this sounds like a huge amount of complexity, Linus! No sane
> PL would ever do this!" But we've done this for text, because the tradeoffs are
> worth it -- Go ships out of the box with rich support for full UTF-8 text.
> This wasn't always the case. C, for example, has no native string type -- C
> works with bytes and characters, in the same way that current programming
> languages work with pixels and audio file buffers.
>
> I submit to you: it doesn't have to be this way! We can create a world where
> we can program with rich visual and sonic information with the same ease with
> which we work with text. That day can't come quick enough.

The twist was treating model output as uncertain by requiring explicit
confidence thresholds before branching. That turned out to be just as useful
for statistics and scientific modelling, and the language grew around it.
[DESIGN.md](DESIGN.md) covers the media design.

Related work worth reading:
[Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
(confidence-gated conditionals), ViperGPT (image methods), Scallop (weighted
results), MTP (schema-as-prompt extraction), EvaDB (cached model calls), and
Wolfram Language (`missing` instead of exceptions).

If Brendan Eich could do JavaScript in 10 days, watch me do monty in 3.

Monty is an experiment, not production software.
