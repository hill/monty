# monty

Monty is a statically typed programming language built for situations where your
data is noisy, incomplete, or uncertain.

In most languages, an uncertain measurement immediately collapses into a plain
floating-point number. Once that happens, the compiler cannot warn you if you
mix up metres and seconds, forget to account for correlation between two
variables, or act on a noisy estimate as if it were a confirmed fact. Monty
keeps uncertainty, physical units, and data constraints inside the type system.
A distribution stays a distribution until you state the confidence level that
you need to act on it.

Everything ships in a single Rust binary, including packages for curve fitting,
Bayesian inference, causal graphs, bioinformatics, scientific imaging, media,
and web services.

## Why this matters

Consider a made-up medical test that detects a condition 90% of the time when
the disease affects roughly 1% of people. What does a positive result actually
mean?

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

Even with a 90%-accurate test, a single positive result means there is only
about a 20% chance that the patient has the disease. If you remove `@ 0.95` from
the `if` condition, Monty will not run the program. You have to decide explicitly
how confident you need to be before your code branches on an uncertain result.

In Python, R, or Julia, you can achieve all of this with libraries, but you have
to wire several packages together by hand and remember every convention
yourself. Monty gives you one consistent environment where distributions, units,
validation rules, and side effects are checked before your code runs.

## Install

You need [Rust](https://rustup.rs) and [`just`](https://just.systems).

```sh
just install
monty repl
```

This command builds and installs `monty` into `~/.cargo/bin`. The binary
includes the standard library, the language server (LSP), and the notebook
server. Run `monty new survey` to create a new project, or run `monty guide` to
view short example cards for specific topics.

## Tour

The [guide](docs/guide) documents each part of the language in detail. Start
with [A first program](docs/guide/tour.md) if you are new to Monty.

### Uncertain numbers

Arithmetic automatically propagates uncertainty across distributions. When you
use the same distribution variable more than once, Monty preserves the
correlation between those uses (`d - d` is always exactly zero). You can use the
`|` operator to condition a distribution on observed data.

```monty
let depth = gauss(10, 2)
let after = depth | observe(depth, 13, sd: 1)
print(round(mean(depth)), round(mean(after)), p(depth - depth == 0))
```

```text
10 12 1
```

For more details, read [Distributions](docs/guide/distributions.md) and
[Statistics](docs/guide/statistics.md).

### Types, units, and tables

Monty type-checks the entire file before running any code. When you load
external data with `as`, Monty validates every item against the target type.
If you bind a second variable, you get back a list of every validation error
instead of crashing on the first bad row.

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

Units are checked at compile time. If you try to add metres to seconds, you get
a type error before the script runs. See [Types](docs/guide/types.md),
[Units](docs/guide/units.md), and [Tables](docs/guide/tables.md).

### Interactive charts

Save a standalone page that lets readers inspect plotted values by pointer,
touch or keyboard. The page includes the values and works offline.

```monty
use "plot"
let chart = plot.line([1, 2, 3], [8, 3, 6], title: "Demand", y_label: "MW")
chart.interactive().save("demand.html")
chart.save("demand.svg")
```

The original chart still saves as SVG. Use `chart.html()` to get the page as
a string. Only the plotted data travels with the page. The Monty program
runs when you generate it.

### Models and inference

Four built-in packages support scientific modelling:

- `solve` integrates differential equations and solves roots, optimization,
  quadrature, splines, and spectra.
- `fit` estimates model parameters from data and reports confidence intervals.
- `infer` runs posterior sampling for any Monty function.
- `cause` analyses causal graphs to tell you what the data can identify.

Each package checks whether your data actually supports a unique answer and
warns you when it does not. In the example below, `a` and `b` only appear as
the product `a * b`. Because changing `a` and `b` together produces the same
curve, the data cannot identify either parameter on its own:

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

Read [Mechanisms](docs/guide/mechanisms.md) for examples of all four packages.

### Services and derives

External dependencies are declared as `service` interfaces, and concrete
implementations are written as `layer` values. In tests, you can swap in a fake
layer with `provide` without editing the function under test. You can also use
`@derive` to generate boilerplate for HTTP servers and clients, command-line
parsers, CSV readers, and SQLite tables directly from your type and service
definitions.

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

Calling `Batches.serve(8080)` starts an HTTP server that implements this
service. Calling `Batches.client(url)` creates a layer that forwards calls to a
remote server. See [Services](docs/guide/services.md) and
[Derives](docs/guide/derives.md) for more examples.

### Images, audio, and video

Measurements taken directly from a file—such as image dimensions, pixel values,
and timestamps—are exact. Results that come from a machine-learning model (such
as OCR, object detection, or transcription) include a confidence score and the
name of the model that produced them.

```monty
let photo = image("examples/bus.jpg")
print(photo.width, photo.height)

for person in photo.find("person") @ 0.5 {
  print(person)
}

let call = audio("examples/call.m4a")
print(call[10s:45s])
```

To run perception models locally, run `monty setup`. That command requires
[`uv`](https://docs.astral.sh/uv/) and installs the models in an isolated
Python process. Video operations require `ffmpeg`. The `describe` and `ask`
operations connect to an OpenAI-compatible model server such as Ollama.

See [Media](docs/guide/media.md), [Pixels](docs/guide/pixels.md), and
[Imaging](docs/guide/imaging.md) (for measuring micrographs and gels).

## Packages

All 18 standard packages are compiled directly into the `monty` binary. You can
import any of them with `use "<name>"` without installing anything else. Run
`monty doc <name>` to see the public API of a package.

| Package | What it provides |
|---|---|
| `stats` | Summaries, probability distributions, hypothesis tests, regression, survival analysis, resampling, and clustering |
| `bio` | DNA/RNA/protein sequences, FASTA/FASTQ/BAM/VCF I/O, alignment, genomic intervals, and variant calling |
| `imaging` | Scientific image measurement for micrographs and gels, including calibrated object counting |
| `solve` | ODE integration, root finding, optimization, numerical integration, splines, and spectra |
| `fit` | Curve and parameter fitting with confidence intervals and identifiability checks |
| `infer` | Posterior sampling for any Monty function, chain-mixing checks, and model comparison |
| `cause` | Causal graph identifiability checks and effect estimation |
| `linalg` | Matrix operations and factorisations |
| `math` | Powers, roots, logarithms, trigonometry, and hyperbolic functions |
| `date` | Validated calendar dates and date arithmetic |
| `plot` | SVG, interactive HTML and terminal charts |
| `csv`, `sqlite` | Typed CSV and SQLite row reading and writing |
| `http` | HTTP server and client with routes derived from types |
| `web` | HTTP, server-sent events, and WebSockets implemented in Monty on top of sockets |
| `sys` | Environment variables, file paths, subprocesses, and digests |
| `chroma` | Colour spaces from linear light to OKLCH |
| `robot` | Pose math with checked coordinate frames and time-aligned sensor logs |

See [Packages](docs/guide/packages.md) to learn how to write your own packages
and call C libraries through FFI.

## Demos

| Demo | What it shows |
|---|---|
| [enzyme](demos/elucidation/enzyme.mt) | Measuring how puromycin affects an enzyme reaction |
| [outbreak](demos/elucidation/outbreak.mt) | Checking whether the textbook fit for a 1978 flu outbreak holds up |
| [stones](demos/elucidation/stones.mt) | Investigating Simpson's paradox in kidney stone treatment data |
| [variants](demos/genomes/variants.mt) | Calling variants from sequencing reads and predicting protein effects |
| [cells](demos/imaging/cells.mt) | Counting cells in a micrograph and testing how sensitive the count is to thresholds |
| [poll](demos/apps/poll/main.mt) | Building a live poll with server-sent events |

Browse the rest in [`demos`](demos/README.md).

## Tools

- `monty test` runs inline `test` blocks and examples from doc comments.
- `monty lint` checks types without running the program. `monty fmt` formats
  files into one standard style.
- `monty notebook` opens a `.mt` file as a reactive notebook that reruns cells
  when their dependencies change. `monty export` writes the notebook as a
  single HTML file.
- [`editors`](editors/README.md) explains how to configure VS Code, Helix, Vim,
  and Emacs.
- `monty mcp` and `monty mentat` provide static analysis tools for coding
  agents. Agents can start by reading [`llms.txt`](llms.txt).

See [Commands](docs/guide/commands.md) for the full command-line reference. The
`www` directory contains the website and a WebAssembly playground that runs
Monty in the browser.

To build and test Monty itself, run `just build` (which puts the release binary
in `target/release`) and `just test` (which runs the test suite). Read
[`docs/rust.md`](docs/rust.md) for implementation details and browse
[`docs`](docs) for design notes and proposals.

## Background

Monty started as an attempt to build the language that Linus Lee describes in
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

The original idea added one rule: model outputs are uncertain, and the compiler
requires an explicit confidence threshold before branching on them. That same
rule turned out to solve an even broader problem in statistics and scientific
modelling, where uncertain estimates are routinely treated as exact numbers.
Monty grew around that idea. Read [DESIGN.md](DESIGN.md) for the original
media-native design.

Related work worth reading:
[Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
introduced confidence-gated conditionals. ViperGPT inspired image methods,
Scallop inspired weighted results, MTP inspired using types as prompts for
extraction, and EvaDB inspired caching model results. Wolfram Language inspired
the `missing` value as an alternative to exceptions.

If Brendan Eich could do JavaScript in 10 days, watch me do monty in 3.

Monty is an experiment, not production software.
