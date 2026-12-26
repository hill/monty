# monty

A statically typed language for finding out how something works from evidence.
An uncertain number is a distribution, and it stays one until you say how sure
you need to be. Fitting, inference, cause and effect, genomes, images and web
services come in one binary.

Here is a medical test that is right about nine times in ten, for an illness
that one person in a hundred has. The figures are made up. What does a positive
result mean?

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

Without the `@ 0.95` this program is refused before it runs.

## Install

You need [Rust](https://rustup.rs) and [`just`](https://just.systems).

```sh
just install
monty repl
```

That puts `monty` in `~/.cargo/bin`, with the packages, the language server and
the notebook inside it. `monty new survey` starts a project, and `monty guide`
prints a card of examples about a topic.

## A tour

The [guide](docs/guide) has a page on each of these, starting with
[a first program](docs/guide/tour.md).

### Uncertain numbers

Arithmetic carries the uncertainty along. A value used twice stays correlated
with itself, so `d - d` is exactly zero. A bar conditions on evidence.

```monty
let depth = gauss(10, 2)
let after = depth | observe(depth, 13, sd: 1)
print(round(mean(depth)), round(mean(after)), p(depth - depth == 0))
```

```text
10 12 1
```

More in [distributions](docs/guide/distributions.md) and
[statistics](docs/guide/statistics.md).

### Types, units and tables

The whole file is checked before any of it runs. Data from outside comes in
through `as`, which checks each row and tells you what is wrong with the others.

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

Adding metres to seconds is refused. More in [types](docs/guide/types.md),
[units](docs/guide/units.md) and [tables](docs/guide/tables.md).

### Explanations and evidence

`solve` runs a mechanism, `fit` finds its parameters, `infer` gives their
posterior, and `cause` says what a graph of causes lets the data answer. Each
says so when the data cannot settle the question. Here `a` and `b` only ever act
together.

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

More in [mechanisms](docs/guide/mechanisms.md).

### Services and derives

A service names something outside the program, and a layer answers it. A test
provides another layer and leaves the code alone. `@derive` writes the server,
the client, the command line, the CSV reader or the database rows from a type.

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

`Batches.serve(8080)` puts it on the web, and `Batches.client(url)` is a layer that
asks a server. More in [services](docs/guide/services.md) and
[derives](docs/guide/derives.md).

### Images, audio and video

Pixels, extents and time are exact. What a model sees or hears comes with
its score and the name of the model.

```monty
let photo = image("examples/bus.jpg")
print(photo.width, photo.height)

for person in photo.find("person") @ 0.5 {
  print(person)
}

let call = audio("examples/call.m4a")
print(call[10s:45s])
```

`monty setup` installs the models, which run on your own machine in a Python
process of their own. It needs [`uv`](https://docs.astral.sh/uv/). Videos need
ffmpeg, and `describe` and `ask` need a model server such as Ollama. More in
[media](docs/guide/media.md), [pixels](docs/guide/pixels.md) and
[imaging](docs/guide/imaging.md), which measures micrographs and gels.

## Packages

These are inside the binary, so `use "stats"` works with nothing installed.
`monty doc stats` prints what one offers.

| Package | Holds |
|---|---|
| `stats` | Summaries, distributions, tests, regression, survival, resampling, clustering |
| `bio` | Sequences, the files that hold them, alignment, intervals and variants |
| `imaging` | Micrographs and gels as numbers, with objects counted and measured in real units |
| `solve` | Differential equations, roots, minima, areas, splines and spectra |
| `fit` | A mechanism fitted to data, with intervals, or the reason it cannot be |
| `infer` | Posteriors of any Monty function, with checks that the chains mixed and models compared |
| `cause` | What a graph of causes lets the data say, and the effect it allows |
| `linalg` | Matrices, and what they factor into |
| `math` | Powers, roots, logs and trigonometry |
| `date` | Calendar dates, checked as they are read, and the days between them |
| `plot` | Charts, as SVG or as text in a terminal |
| `csv`, `sqlite` | Rows from a file or a database, checked against a type |
| `http` | A server and a client, with routes that a type can derive |
| `web` | HTTP, server-sent events and websockets, written in monty on sockets |
| `sys` | The environment, paths, processes, digests |
| `chroma` | Colour spaces, from linear light to OKLCH |
| `robot` | Poses whose frames the checker compares, and sensor logs lined up in time |

[Packages](docs/guide/packages.md) covers writing your own and calling a C
library.

## Demos

| Demo | What it asks |
|---|---|
| [enzyme](demos/elucidation/enzyme.mt) | What does puromycin change in an enzyme? |
| [outbreak](demos/elucidation/outbreak.mt) | Does the textbook story of a 1978 flu outbreak hold up? |
| [stones](demos/elucidation/stones.mt) | Which kidney stone treatment is better, when the totals and the groups disagree? |
| [variants](demos/genomes/variants.mt) | Which letters of this genome differ, and what does each do to a protein? |
| [cells](demos/imaging/cells.mt) | How many cells are in the picture, and how much does the threshold matter? |
| [poll](demos/apps/poll/main.mt) | Can a poll move on every open screen? |

[`demos`](demos/README.md) lists the rest.

## Tools

- `monty test` runs the `test` blocks that sit beside the code, and the examples
  in its doc comments.
- `monty lint` checks without running anything, and `monty fmt` has one style.
- `monty notebook` opens a `.mt` file as a notebook whose cells rerun when what
  they depend on changes. `monty export` writes it as one HTML page.
- [`editors`](editors/README.md) covers VS Code, Helix, Vim and Emacs.
- `monty mcp` and `monty mentat` serve coding agents, which can start with
  [`llms.txt`](llms.txt).

[Commands](docs/guide/commands.md) has the rest. `www` holds the website, with a
playground that runs Monty in the browser.

To work on Monty itself, `just build` leaves the binary in `target/release`, and
`just test` runs everything. [`docs/rust.md`](docs/rust.md) describes how it is
built, and the other notes in [`docs`](docs) argue for its design.

## Where it came from

Monty began as an attempt at the language Linus Lee asks for in
[Media-native programming languages](https://stream.thesephist.com/updates/1634798898).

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

It added one thing. What a model sees is uncertain, so the language would not let
you branch on it without saying how sure you need to be. That rule turned out to
be what science needs, and Monty grew around it. [DESIGN.md](DESIGN.md) has the
thinking on media.

The papers it steals from are worth reading.
[Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
supplied the conditionals, ViperGPT the methods on an image, Scallop the weighted
results, MTP the schema as a prompt and EvaDB the cache of answers. Wolfram
Language gave it `missing` in place of exceptions.

If Brendan Eich could do JavaScript in 10 days, watch me do monty in 3.

It is an experiment, and not yet a tool to depend on.
