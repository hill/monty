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

Underneath the model there is an exact layer, because an image that can only
be asked questions is not first class. Extent, pixels and colours are facts,
so none of this costs a model or returns a distribution.

```
monty> let shot = image("chart.png")
monty> print(shot.width, shot.height)
800 400
monty> shot[212, 80]
#1e1e2e
monty> shot[200:340, 80:190].pixels().tally()[0]
{value: #e9e6f3, count: 2034}
monty> shot near image("golden.png") within 2
false
monty> assert shot near image("golden.png") within 2
error (line 1): assert shot near image("golden.png") within 2
  4712 of 480000 pixels differ by more than 2
  worst at 48,151: #e9e6f3 against #1e1e2e
```

[`docs/pixels.md`](docs/pixels.md) has the design and
[the guide](docs/guide/pixels.md) has the tour.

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

If you are working *on* monty rather than with it, install it editable so
the `monty` and `monty-lsp` on your PATH follow the checkout:

```sh
just install
```

Without that, the editor's language server keeps running whatever was
installed when you last ran `uv tool install`, and reports parse errors
for syntax the checkout has since gained.

One-liners skip the file.

```sh
monty -e 'mean(20 to 40)'                       # 29.6
monty -e 'std.collect(std.counting(1).take(3))' # [1, 2, 3]
echo 'p(gauss(10, 2) > 12)' | monty -           # 0.17
```

`monty -e` evaluates inline code and prints the trailing value in its
canonical presentation, `monty -` reads a program from stdin, and a
`#!/usr/bin/env monty` first line makes a file its own command. In eval
and the REPL a bare package name imports itself when it resolves on the
search path, so `std` needs no `use` line there. A file keeps its imports
written down. State that should survive between calls gets
`monty session` (JSON lines over stdio) or `monty mcp`, one interpreter
per named session. The `sys` package covers the machine outside the
program, `sys.env`, `sys.cwd`, `sys.write` and `sys.sh`, and
`monty lint --json` reports findings as data.
[`docs/eval.md`](docs/eval.md) has the design.

The REPL colours code as you type it, not after you press enter. An entry
that ends on an open bracket or an open string keeps going on the next
line, indented, so a type or a function is typed as written. Enter submits
once the entry closes, and alt-enter or ctrl-j opens a line at any point.
Tab indents where only whitespace sits to its left, and otherwise
completes bindings, builtins, keywords and members after a dot. Shift-tab
takes an indent level back. History in `~/.monty/history` recalls a whole
block as one entry. Ctrl-d or a double ctrl-c leaves. An interrupted entry
dies alone, and the session and its bindings survive.

Without a terminal, on a pipe or under `NO_COLOR`, the REPL reads plain
lines instead and continues an unfinished entry on a `...` prompt.

Run a file with `monty run examples/dice.mt`. A trailing value is displayed
with Monty's canonical presentation, just as it is in the REPL. The language
and distribution core have no model dependencies.

Monty also includes its own formatter and linter. Both commands operate on all
`.mt` files beneath the current directory and deliberately take no
arguments, configuration, or style options:

```sh
monty fmt
monty lint
```

There is one canonical Monty format. `monty fmt` rewrites files in place, while
`monty lint` parses and statically checks them without running the programs.

Tests live beside the code they check. A `test` block is skipped by
`monty run`, checked by `monty lint`, and run by `monty test`:

```
test "owed subtracts a discount" for {discount, want} in [
  {discount: 5, want: 15},
  {discount: 0, want: 20},
] {
  assert owed(one_line_order(discount)) == want
}
```

The `for` clause is the ordinary loop clause, so each case is a separate
test named by its own presentation. `assert` shows both sides of a failed
comparison, `assert fails { ... }` checks an error path, and `before`/`after`
blocks wrap each test in its own scope. `a near b` is approximate
equality for anything that went through arithmetic, one part in a million
by default, `mean(two) near 7 within 0.5` to say how close, because
`0.1 + 0.2 == 0.3` is false in every float language and monty would
rather you never discover that in a test. `~` measures similarity and
`near` judges closeness, so `"cat" near "kitten"` is refused with the
honest spelling, `"cat" ~ "kitten" > 0.8`. See
[`docs/testing.md`](docs/testing.md) and [`docs/near.md`](docs/near.md).

`just test` runs the Python suite and ends with a line per area of the language,
so a run says which parts are working:

```text
  schemas and marshalling       57
  streams and generators        23
  formatter                      5  1 FAILED
```

Each test file is one area and its name is a marker, so `just test-area
schemas` or `pytest -m "streams or generics"` runs part of the suite.

Open the Git-diffable example notebook or export it to standalone HTML:

```sh
monty notebook examples/interactive.mt
monty export examples/interactive.mt
```

Notebook cells are ordinary comments and Monty code in the same `.mt` file;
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
the canonical presentation for other values. A record or list too long for
one line wraps, one entry per line in source style, so a parsed export
prints readably; a `Json` value displays its data as indented JSON.

monty is strongly typed in the TypeScript style. `let` types are inferred,
function parameters need annotations, return types are inferred, and the
whole file is checked before anything runs.

```
fn cars(p: Image, cutoff: num) -> Region[] {
  return p.find("car") @ cutoff
}
```

The type grammar is `num`, `str`, `bool`, `dur`, the six media types,
`Json`, `T[]`, `Dist[T]`, `{field: T}`, `fn(T) -> R` and `T?` for a value
that may be `missing`. An optional narrows through `if x == missing { }
else { }` and takes a default with `x ?? 0`. The payoff is that the
evidence discipline is static. Branching on a `Dist[bool]` is a compile
error with the `@` fix-it, not a runtime surprise.

### Schemas

The type is the schema. A `type` declaration can carry literal choices,
`where` constraints and defaults, and untyped data enters typed code
through one door, `as`.

```
type Currency = str in ["USD", "AUD", "EUR"]

type Receipt = {
  currency: Currency = "AUD",
  tax: num?,
  total: num where it >= 0,
  vendor: str,
}

let receipt = json("export.json") as Receipt
let paid = receipt.total + (receipt.tax ?? 0)
```

`json(path)`, `json_text(text)` and `read(path)` read files; the first two
return `Json`, a value with no fields and no methods. `raw as Receipt`
validates and either returns a `Receipt` or stops the cell listing every
issue with its path. `raw as? Receipt` returns `missing` instead, and
Binding the issues is what stops a conversion from raising:
`let receipt, issues = raw as Receipt` gives a `Receipt?` and the issue
list instead of ending the cell. The same binding over a list type
partitions a mixed export in one line,
`let orders, bad = raw as Order[]`, into the rows that fit, converted,
and the issues of the rows that do not, with `[row]` paths; and
`raw @ Order[]` keeps just the rows that fit, the same gesture as
`regions @ 0.9`. Records copy
with `{...receipt, seen: 3s}`, types compose with `Receipt & {seen: dur}`,
and `img.ask(Receipt)` sends the same type to the vision model as a JSON
schema, with enums, bounds and required fields intact. See
[`examples/orders.mt`](examples/orders.mt).

### Pattern matching

```
match receipt {
  {tax: missing, total: t} if t > 300 => "review"
  {vendor: "ACME"} => "acme"
  _ => "auto"
}
```

The first matching arm wins, `or` joins alternatives, guards are ordinary
conditions, and a brace after `=>` opens a block. The checker proves the
arms cover every shape and names the one they miss, so `match b { true =>
1 }` on a bool fails with "match does not cover false". An arm for
`missing` narrows the later arms, which is how an optional field becomes
usable. [`docs/patterns.md`](docs/patterns.md) has the design.

### Doc comments

```
## What a receipt actually cost, tax included when there is a tax line.
##
##   charged({vendor: "A", total: 10, tax: 2, currency: "AUD"})  #=> 12
fn charged(r: Receipt) -> num {
  return r.total + (r.tax ?? 0)
}
```

A `##` block sits on a `let`, `fn` or `type` and floats nowhere. `[name]`
references resolve through the checker, so a doc that names a renamed
function fails `monty lint`. An indented `#=>` line is a doctest that
`monty test` runs against the value's canonical presentation, and
`monty doc file.mt` prints a file's public names with their docs.
[`docs/comments.md`](docs/comments.md) has the design.

### Strings and functions

A function whose body is one expression can say so: `fn double(n: num)
=> n * 2`, and inline, `xs.filter(fn(line: str) => len(line) > 0)`. The
`=>` is the same arrow a match arm uses, a block body keeps its explicit
`return`, and `fn(n: num) => {value: n}` returns the record a block
could not.

`f"{o.id} owes {o.total}"` interpolates any expression; strings insert
raw and every other value uses its canonical presentation, so there is
no format-specifier language to learn. `+` concatenates two strings and
nothing else; mixing types is what f-strings are for. Functions are
values, and `fn(x: num) -> num { return x * 2 }` is an expression, so
`xs.map(fn(s: str) -> num { return len(s) })`, `filter` and
`reduce(f, init)` cover the fold patterns without naming throwaway
helpers. Parameters may take defaults, `fn total(base: num, rate: num =
0)`, and callers may name any argument, `total(100, rate: 0.5)`, the
convention the builtins already use. Destructuring works in `let`,
parameters and `for` loops: `let {vendor, total} = receipt`,
`let [first, ...rest] = xs`, `for {id, total} in orders`; record
patterns are open, rename with `field: name`, and `...` gathers the
rest, mirroring the `{...receipt}` spread. Functions and type aliases
take type parameters:
`fn head[T](xs: T[]) -> T` works over any element type, and
`type Pair[T] = {first: T, second: T}` applies as `Pair[num]`. Inside
the body a `T` is opaque, and every use of a generic function
instantiates it fresh, so one program can call `head` on a `num[]` and
a `str[]` without the two uses touching.

### The standard library

`std` ships beside the interpreter and is an ordinary monty package, so
`use "std"` works with nothing installed and the source in `std/std.mt`
reads as an example of the language:

```
use "std"

let evens = std.keep(std.counting(1), fn(n: num) -> bool { return n % 2 == 0 })
print(std.collect(evens.take(4)))       # [2, 4, 6, 8]
```

It holds the lazy stream combinators (`collect`, `keep`, `map_stream`,
`take_while`, `drop_while`, `enumerate`, `counting`) and the list helpers
that are not primitive enough to be builtins (`first`, `last`, `any`,
`all_of`, `reverse`, `unique`, `chunks`).

### Packages

A package is a directory of `.mt` files, imported by path and reached
through a namespace that defaults to the last segment:

```
use "packages/sqlite"
use "vendor/analytics" as stats

let db = sqlite.open("shop.db")
fn rows(d: sqlite.Db) -> num { ... }
```

Paths resolve relative to the importing file, everything top-level is
exported except names starting with `_`, and a module is checked and run
once. Checking never executes a module, so `monty lint` and the language
server stay side-effect free.

A spec starting with `./` is a path; anything else is a package, looked
for in `$MONTY_PATH`, then any `monty_packages` directory beside the file
or above it, then `~/.monty/monty_packages`. A package is only a
directory, so installing one is putting it where monty looks:

```sh
git clone https://github.com/hill/monty-sqlite ~/.monty/monty_packages/sqlite
```

A package may also bind a C library, by declaring it:

```
foreign "sqlite3" {
  struct Point { x: f64, y: f64 }
  fn sqlite3_open_v2(path: cstr, db: out, flags: i32, vfs: ptr) -> i32
  fn qsort(base: ptr, n: i64, size: i64, compare: fn(ptr, ptr) -> i32)
}
```

Parameters may be named, a `struct` crosses by value as an ordinary
record, and a monty function may be passed as a C callback. A callback
that fails cannot unwind through a C frame, so its failure is held, C is
given a defined value, and it is raised again at the call site.

The C types are spelling for the marshalling; the monty-facing signature
is ordinary monty. Only `run` and `test` load a library, so linting a
project still runs nothing.
[monty-sqlite](https://github.com/hill/monty-sqlite) is the worked
example, a driver that binds libsqlite3 directly and whose rows arrive as
`Json` to convert at the call site:

```
use "sqlite"

let db = sqlite.open("shop.db")
let orders, issues = sqlite.all(db, "select * from orders") as Order[]
sqlite.query(db, "select * from orders where total > :min", {min: 100})
for row in sqlite.rows(db, "select * from big", {}) { ... }
```

See [`docs/packages.md`](docs/packages.md).

### Text and streams

`read(path)` is a file as a `str`, and `s.lines()` and `s.split(",")`
take strings apart, `s.matches("^error")` and `s.search("[0-9]+")` are a
small regular-expression surface, and `s.replace(from, to)` is plain
text. `starts_with`, `ends_with`, `index_of` (a `num?`, so `?? -1` is
the old-school spelling), `repeat`, `pad_start`/`pad_end` and
`trim_start`/`trim_end` round out the everyday set, `ord` and `chr`
reach character codes, and `round(x, 2)` finally says how many decimals
you meant. Data that arrives, rather than rests, is a
`Stream[T]`, a lazy single-use sequence that `for` pulls one element at
a time: `stdin()` yields piped lines until EOF, `tail("server.log")`
follows a file forever, and `watch("inbox/*.jpg")` yields each matching
path once, existing files first. `take(n)` bounds an unbounded stream;
everything else, `len`, indexing, `map`, belongs to lists, which a `for`
body collects into. A function containing `yield` is a generator and
returns a `Stream`, lazily, so filters and transforms over streams are
three-line functions. Model calls inside a stream loop hit the ordinary
cache, so a monitor that crashes and restarts repeats no work.
A socket is a conversation, not a stream. `connect(host, port, timeout: 5s)`
returns a `Socket` whose `send` writes exactly its text, `lines(idle: 10s)`
reads newline-framed replies lazily, and `close` ends it, while `serve(port)`
takes one caller at a time on loopback. `connect` also takes `tls: true`,
and byte-honest reads, `read_line()`, `read(n)`, `read_all()`, `read_raw(n)`
and `send_raw(bytes)`, carry framed protocols.
[`docs/streams.md`](docs/streams.md) has the design.

### The web

```
use "web"
let r = web.get("https://example.org")     # -> {status, ok, headers, body, url}
web.json("https://api.example/data") as {name: str, stars: num}
web.markdown("https://blog.example/post")  # the page as markdown, for reading
for e in web.events(url) { print(e.data) } # server-sent events, lazily
let s = web.ws("wss://echo.example")       # websocket, handshake verified
web.ws_send(s, "hi")
for m in web.ws_messages(s) { print(m) }
for r in web.listen(8080) {                # a tiny loopback server
  web.reply(r, 200, "hello")
}
```

The whole package is monty code in [`web/web.mt`](web/web.mt), HTTP/1.1
and chunked framing and redirects and SSE and websocket frames and an
HTML-to-markdown converter, sitting on nothing but sockets, `ord`/`chr`
and `sys.random`. A non-2xx status is data on the record, not a failure.
[`docs/web.md`](docs/web.md) has the design and the boundary rule.

### Distributions

```
let d = gauss(10, 2) + choice([1, 2, 3])
let commute = 20 to 40 # a stated 90% interval, lognormal when positive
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

`a to b` states a 90% interval as a distribution, lognormal when both ends
are positive so a commute never goes negative, and `examples/napkin.mt`
prices a training run with nothing else.
[`docs/estimates.md`](docs/estimates.md) has the design.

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

`editors/vscode` holds a VS Code extension. A `.mt` file with `# %%` cells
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
cell identity, the error model, pattern matching, schemas, doc comments and
guardrails, live in [`docs/`](docs/). [`docs/proposals/mentat.md`](docs/proposals/mentat.md) is the largest of
them: what a compiler could answer if asking it were free, which is the
case when the thing asking is a program. [`docs/proposals/demos.md`](docs/proposals/demos.md) writes the programs those
notes would allow, so you can read the composition before any of it exists.

monty is an experiment, not a tool you should depend on. The fun is in what it
feels like when `"car" in photo` is a sentence the computer can evaluate.
