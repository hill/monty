# monty

An experimental statically typed language where images, audio and video are
native types, and every perceptual result is a probability distribution.

Programming languages treat strings as native values with search, slice and
compare built in. Media gets opaque byte buffers. Linus Lee's essay
[Media-native programming languages](https://stream.thesephist.com/updates/1634798898)
asks what changes when `photo.findAll(:car)` is a language primitive. monty is
a small interpreter that tries it, with one addition. Perception is uncertain,
so the language makes distributions a native value kind and refuses to let you
branch on one without saying how sure you need to be.

See [DESIGN.md](DESIGN.md) for the proposed boundary between media-native
language features and ordinary libraries, including typed LLM extraction.

If Brendan Eich could do JavaScript in 10 days, watch me do monty in 3.

## Inspiration

Linus Lee, [Media-native programming languages](https://stream.thesephist.com/updates/1634798898):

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

```
monty> let photo = image("desk.jpg")
monty> photo.find("coffee mug")
[<coffee mug 212,80 340,190> ~ bernoulli(0.91) via yolo-world]
monty> photo.text()
"Q3 Roadmap, draft"
monty> photo ~ "a tidy desk"
0.31
monty> let cars = image("street.jpg").count("car")
monty> if cars > 2 { }
error: branching on a distribution without a confidence level
  try: if p(d) > 0.9 { } or if (d) @ 0.9 { }
monty> if (cars > 2) @ 0.9 { print("busy street") }
```

Everything runs locally. Detection is YOLO-World, OCR is Apple's Vision
framework, similarity is MobileCLIP, transcription is mlx-whisper, and the
describe, ask and extract operations go through any OpenAI-compatible server
(llama.cpp, LM Studio or Ollama), found automatically or set with
`MONTY_VLM_URL` and `MONTY_VLM`.
Results are cached in SQLite keyed on model and content hash, so repeating a
question on the same file is free.

## Setup

Install the core language and start the REPL:

```sh
uv tool install .
monty repl
```

Run a file with `monty run examples/dice.monty`. A trailing value is displayed
with Monty's canonical presentation, just as it is in the REPL. The language
and distribution core have no model dependencies.

Monty also includes its own formatter and linter. Both commands operate on all
`.monty` files beneath the current directory and deliberately take no
arguments, configuration, or style options:

```sh
monty fmt
monty lint
```

There is one canonical Monty format. `monty fmt` rewrites files in place, while
`monty lint` parses and statically checks them without running the programs.

Open the Git-diffable example notebook or export it to standalone HTML:

```sh
monty notebook examples/interactive.monty
monty export examples/interactive.monty
```

Notebook cells are ordinary comments and Monty code in the same `.monty` file;
outputs and transient UI state are not written into source control. The local
notebook derives dependencies from the Monty AST, marks invalid output stale,
reacts to `slider` values without callback code, and leaves model-backed cells
for an explicit run. Distribution, image, region, audio, video, transcript, and
gallery values have rich renderers. Exports embed their media and need no
running Monty server.

Media support is optional. `monty setup` creates a separate runtime for OCR,
detection, similarity and transcription; model weights download on first use.
Video and Ollama-backed vision operations additionally need:

```sh
monty setup
brew install ollama ffmpeg
ollama pull qwen3-vl:4b
```

## The language

Values are numbers, strings, bools, lists, records, durations (`3.5s`),
`missing`, media and distributions. `let`, `fn`, `if`, `for` behave as you
would expect. `#` starts a comment.

Every value has a canonical Monty presentation. The REPL, scripts, and
notebooks display a trailing expression using it automatically; users never
call a formatting or `pretty` function. `print` writes strings as text and uses
the canonical presentation for other values.

monty is strongly typed in the TypeScript style. `let` types are inferred,
function parameters need annotations, return types are inferred, and the
whole file is checked before anything runs.

```
fn cars(p: Image, cutoff: num) -> list[Region] {
  return p.find("car") @ cutoff
}
```

The type grammar is `num`, `str`, `bool`, `dur`, the six media types,
`list[T]`, `Dist[T]`, `{field: T}`, `fn(T) -> R` and `T?` for a value that
may be `missing`. An optional narrows through `if x == missing { } else { }`.
The payoff is that the evidence discipline is static. Branching on a
`Dist[bool]` is a compile error with the `@` fix-it, not a runtime surprise.

### Distributions

```
let d = gauss(10, 2) + choice([1, 2, 3])
mean(d)
sd(d)
sample(d)
hist(d)                # explicit histogram view
boxplot(d)             # explicit box-plot view
density(d)             # explicit density view
p(d > 12)             # probability
p(d > 15 | d > 10)    # conditional probability
d | d > 10            # the distribution of d conditioned on d > 10
```

Conditioning weights the shared sample vector rather than resampling, so
`d | a | b` accumulates evidence and the posterior stays correlated with the
prior. `and`, `or` and `not` lift over `Dist[bool]`, so `d | (a and b)`
conditions on both. `observe(x, 0.3, sd: 0.1)` is soft evidence that `x` was
measured as 0.3 with Gaussian noise, for conditioning on a continuous value.
`ess(d)` reports the effective sample size, which falls as evidence
concentrates the weight. Every distribution carries `MONTY_SAMPLES` samples
(2000 by default), one count per process because samples pair by index.

Reusing a variable stays correlated, so `d - d` is exactly 0. Branching on
evidence needs a confidence level, written `@`. The form `(d > 12) @ 0.9`
collapses evidence to a bool by asking whether the probability clears 0.9.
Probability uses mathematical notation: `p(x)` is the probability of evidence
`x`, while `p(x | y)` is the probability of `x` given `y`. The pipe by itself
conditions any distribution, so `mean(d | d > 10)` computes a conditional mean.
This idea comes from
[Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf).

### Media

One method family covers the three types.

```
let img = image("desk.jpg")
img.text()                      # OCR
img.find("mug")                 # regions with evidence, filter with @ 0.8
img.count("mug")                # a distribution over ints
img.describe()  img.ask("what brand is the laptop?")
img.ask({total: "num", vendor: "str"})   # the record is the schema
img ~ "a tidy desk"             # CLIP similarity
"mug" in img                    # Bernoulli evidence

let call = audio("call.m4a")
call.text()                     # transcript with word timestamps
call.find("budget")             # [3s]
call[10s:45s]                   # time slice

let vid = video("driveway.mp4")
vid.find("car", every: 2s)      # clips where a car appears
vid.frames(every: 5s)           # a list of images
```

A region is itself an image, so `img[hits[0]].text()` reads the text inside a
detection. Every perceptual value prints its provenance, which model produced
it and with what evidence.

## Editor support

`editors/vscode` holds a VS Code extension. A `.monty` file with `# %%` cells
opens as a native notebook, with Markdown cells, run buttons, execution
counts, rich outputs and a Monty kernel, and a plain script opens as text.
The extension also contributes a TextMate grammar, a bell-curve file icon,
**Export Notebook to HTML** and **Open in Browser Notebook** commands, and a
language client. The server is `monty-lsp` (installed by
`uv sync --extra lsp`), which runs the real parser and checker, so you get
typed hover (`crowd: Dist[num]`), go-to-definition, unknown-name and type
diagnostics with column ranges, and completion. The server checks notebook cells as
one program, so names defined in earlier cells resolve in later ones.

Install by symlinking the folder into `~/.vscode/extensions/tomhill.monty-lang`
and running `bun install` inside it. The notebook kernel runs the `monty`
executable from `monty.command`, which expands `${workspaceFolder}`, so a
checkout of this repo can point it at `${workspaceFolder}/.venv/bin/monty`.

## Single binary

`just build` produces `dist/monty`, a 9MB self-contained binary
(PyInstaller). It carries the whole language, the REPL, the checker and
the Ollama-backed ops. The heavy models live outside it. `monty setup`
builds a worker venv under `~/.local/share/monty/runtime` with uv, and
the binary streams OCR, embeddings, detection and transcription to that
worker over stdio. Cache keys match the dev repo, so both entry points
share one result cache.

## Why

The design steals from the papers so you don't have to read them, though you
should. ViperGPT proved the method set, Uncertain\<T\> supplied the
conditionals, Scallop the weighted results, MTP the schema-as-prompt trick,
EvaDB the result cache, and Wolfram Language the discipline of one signature
family and a `missing` value instead of exceptions. The LOTUS and Palimpzest
line of work shows where this goes next, a lazy evaluator that batches and
cascades model calls. That is future work, along with static evidence
annotations and real conditioning.
Design notes with sources for the next ideas, estimates, spatial relations,
cell identity, the error model, pattern matching and schemas, live in
[`docs/`](docs/).

monty is an experiment, not a tool you should depend on. The fun is in what it
feels like when `"car" in photo` is a sentence the computer can evaluate.
