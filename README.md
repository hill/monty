# monty

An experimental statically typed language for finding out how something works
from evidence. Uncertain numbers are distributions, and images, audio and video
are native types.

Programming languages treat strings as native values with search, slice and
compare built in. Media gets opaque byte buffers. Linus Lee's essay
[Media-native programming languages](https://stream.thesephist.com/updates/1634798898)
asks what changes when `photo.findAll(:car)` is a language primitive. monty
tries it, with one addition. Perception is uncertain, so the language makes
distributions a native value kind and refuses to let you branch on one without
saying how sure you need to be.

That rule turns out to be what science needs. monty is for finding out how
something works from evidence, with the uncertainty kept to the end. It ships
packages for statistics, genomes, linear algebra and plots, and
[`demos`](demos/README.md) puts them to work.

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
[<coffee mug 212,80 340,190> ~ score(0.91) via yolo-world]
monty> photo.text()
"Q3 Roadmap, draft"
monty> photo ~ "a tidy desk"
0.31
monty> let wait = 5 to 20
monty> if wait > 4 { }
error (line 1, col 9): branching on a distribution (Dist[bool]) without a confidence level
  try: if p(d) > 0.9 { } or if (d) @ 0.9 { }
monty> if (wait > 4) @ 0.9 { print("bring a book") }
bring a book
```

A detector's score ranks what it found and is not a probability. `count` and
`"mug" in photo` need one, so they are refused until a layer for `Model`
calibrates the detector. [The guide](docs/guide/media.md) shows how.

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
describe, ask and extract operations go through any OpenAI-compatible server.
Ollama and llama.cpp are found on their usual ports, and `MONTY_VLM_URL` and
`MONTY_VLM` name any other, such as LM Studio.
Results are cached on disk, keyed on model and content hash, so repeating a
question on the same file is free.

## Setup

You need [Rust](https://rustup.rs) and [`just`](https://just.systems).

```sh
just install
monty repl
```

That puts one binary in `~/.cargo/bin`, with the language, the packages, the
language server and the notebook inside it. `monty new` starts a project and
`monty guide` prints a card of examples about a topic. If you are working *on*
monty, `just build` leaves the binary in `target/release`.

One-liners skip the file.

```sh
monty -e 'mean(20 to 40)'                       # 28.7564
monty -e 'sys.md5("abc")'                       # "900150..."
echo 'p(gauss(10, 2) > 12)' | monty -           # 0.1685
```

`monty -e` evaluates inline code and prints the trailing value in its
canonical presentation, `monty -` reads a program from stdin, and a
`#!/usr/bin/env monty` first line makes a file its own command. In eval
and the REPL a bare package name imports itself when it resolves on the
search path, so `sys` needs no `use` line there. A file keeps its imports
written down. State that should survive between calls gets
`monty session` (JSON lines over stdio) or `monty mcp`, one state
per named session. The `sys` package covers the machine outside the
program, `sys.env`, `sys.cwd`, `sys.write` and `sys.sh`, and
`monty lint --json` reports findings as data.
[`docs/eval.md`](docs/eval.md) has the design.

`monty mentat` serves static analysis for coding agents through JSON lines.
It reports typed holes, matching expressions, dependency paths, definition
fingerprints, semantic changes, and the impact of unsaved edits. `monty mcp`
exposes the same static service as `monty_ask`, beside tools that check code,
read the guide, and run code and tests with your own access. See [`docs/mentat.md`](docs/mentat.md) for the
protocol and LLM workflows. Coding agents can start with [`llms.txt`](llms.txt).
The reusable [`use-monty-mentat`](skills/use-monty-mentat/SKILL.md) skill gives
agents a query-first editing workflow and worked examples.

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

Monty also includes its own formatter and linter. Both work on every `.mt` file
beneath the current directory, or on the paths you name, and have no style
options:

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

`just test` runs the crates, the tests inside the packages, the examples and the
demos.

Open the Git-diffable example notebook or export it to standalone HTML:

```sh
monty notebook examples/interactive.mt
monty export examples/interactive.mt
```

Notebook cells are ordinary comments and Monty code in the same `.mt` file.
Outputs and transient UI state are not written into source control. The local
notebook derives dependencies from the Monty AST, marks invalid output stale,
reacts to `slider` values without callback code, and leaves model-backed cells
for an explicit run. Distribution, image, region, audio, video, transcript, and
gallery values have rich renderers. Exports embed their media and need no
running Monty server.

[`docs/notebook.md`](docs/notebook.md) has the rules, and `demos/notebooks` has
two worked analyses.

Media support is optional. `monty setup` creates a separate runtime for OCR,
detection, similarity and transcription, and model weights download on
first use. It needs [`uv`](https://docs.astral.sh/uv/), because those models run
in a Python process of their own. The language has no other use for Python.
Video needs ffmpeg, and `describe` and `ask` need a model server such as Ollama:

```sh
monty setup
brew install ollama ffmpeg
ollama pull qwen3-vl:4b
```

A program can bring its own model with `provide`, and a test can stand one in.

## The language

Values are numbers, strings, bools, lists, records, durations (`3.5s`),
`missing`, maps, sets, tables, media and distributions. `let`, `fn`, `if`, `for` behave as you
would expect, and `if` is an expression as well as a statement, so
`let fee = if heavy { 20 } else { 5 }` needs no temporary. `#` starts a
comment.

Every value has a canonical Monty presentation. The REPL, scripts, and
notebooks display a trailing expression using it automatically, and users never
call a formatting or `pretty` function. `print` writes strings as text and uses
the canonical presentation for other values. A record or list too long for
one line wraps, one entry per line in source style, so a parsed export
prints readably. A `Json` value displays its data as indented JSON.

monty is strongly typed in the TypeScript style. `let` types are inferred,
function parameters need annotations, return types are inferred, and the
whole file is checked before anything runs.

```
fn cars(p: Image, cutoff: num) -> Region[] {
  return p.find("car") @ cutoff
}
```

The type grammar is `num`, `str`, `bool`, `dur`, the six media types,
`Json`, `T[]`, `(A, B)`, `Map[K, V]`, `Set[T]`, `Table[T]`, `Stream[T]`,
`Dist[T]`, `num[m/s]`, `{field: T}`,
`fn(T) -> R` and `T?` for a value
that may be `missing`. An optional narrows through `if x == missing { }
else { }` and takes a default with `x ?? 0`. The payoff is that the
evidence discipline is static. Branching on a `Dist[bool]` is a compile
error with the `@` fix-it, not a runtime surprise.

A tuple is a fixed run of positions, each with its own type. `(3, -1)` is
a `(num, num)`, `p[0]` reads a position, and the position has to be
written out because a computed one has no type to give. A tuple compares
position by position, so it orders when every position does, which makes
it a map key and a set element. `let (x, y) = p` and
`for (row, col) in cells` unpack one, and so does a match arm.

```
let dist: Map[(num, num), num] = Map()
dist[(3, -1)] = 7
for (row, col) in [(1, 2), (3, 4)] {
  print(dist.get((row, col)) ?? 0)
}
```

A `Table[T]` holds records a field at a time, struct of arrays. `t.x` is
the whole column, `t[0]` is a row, and arithmetic on a column works a value
at a time. A comparison gives a column of bools, which picks rows out.

```
let t = Table([{x: 0, v: 1}, {x: 10, v: -2}])
let moved = t.with(x: t.x + t.v * 0.1)
moved[moved.x > 1].v.mean()
```

A table has `rows`, `push`, `map`, `filter`, `with`, `sort`, `group_by`,
`take`, `drop`, `chunk` and `windows`. A `Column` has `list`, `map`, `sum`,
`mean`, `sd`, `min` and `max`, and one of bools has `any`, `all` and
`count`. [`docs/tables.md`](docs/tables.md) has the design.

A number can carry a unit, `num[m/s]`. The checker multiplies and divides
units and refuses to add two that differ. Nothing is left of them at run
time. [`docs/guide/units.md`](docs/guide/units.md) has the rules.

```
let far: num[m] = 12
let took: num[s] = 4
let speed: num[m/s] = far / took
```

`&`, `|`, `^`, `<<`, `>>` and prefix `~` are the bitwise operators, over
whole numbers only. A fraction is refused rather than truncated. `|` on a
distribution is the conditional bar instead, so a bitwise `|` inside a
comparison wants brackets. `|>` is a third meaning of the bar, and the
only one that is not a binary operator. `x |> f(a)` calls `f(x, a)`. It
is a suffix at the same precedence as `.`, so it chains left to right and
`a + b |> f()` is `a + f(b)`, exactly as `a + b.f()` is. Brackets are
optional, so `x |> trim` and `x |> trim()` are the same call, and the
formatter leaves whichever you wrote. A dot finds a method and a pipe
finds a function, so `xs.sort()` is the list method and `xs |> sort()`
is the free function of that name, and a program's own helpers chain
left to right through the pipe.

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

`json(path)`, `json_text(text)` and `read(path)` read files. The first two
return `Json`, a value with no fields and no methods. `raw as Receipt`
validates and either returns a `Receipt` or stops the cell listing every
issue with its path. `raw as? Receipt` returns `missing` instead. Binding the
issues stops a conversion from raising, so
`let receipt, issues = raw as Receipt` gives a `Receipt?` and the issue
list instead of ending the cell. The same binding over a list type
partitions a mixed export in one line,
`let orders, bad = raw as Order[]`, into the rows that fit, converted,
and the issues of the rows that do not, with `[row]` paths. When the
shape is not known at all, `j.kind()` says
which of `object`, `array`, `string`, `number`, `bool` or `null` a value
turned out to be, `j.names()` and `j.at(name)` walk an object,
`j.items()` walks an array, `j.text()` renders it back to text, and
`as? num` or `as? str` takes the leaf. Records copy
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

A function whose body is one expression can say so, as in
`fn double(n: num) => n * 2`, and inline,
`xs.filter(fn(line: str) => len(line) > 0)`. The
`=>` is the same arrow a match arm uses, a block body keeps its explicit
`return`, and `fn(n: num) => {value: n}` returns the record a block
could not.

`"${o.id} owes ${o.total}"` interpolates any expression, in any string,
with no prefix. A bare `$` is just a dollar, `"cost $5k"` means what it
says, and `\$` writes a literal `${`. Pasted JSON or a regular expression goes between
`"""` and `"""`, where nothing is an escape. Strings insert raw and every
other value uses its canonical presentation, so there is no
format-specifier language to learn. `+` concatenates two strings and
nothing else, and mixing types is what interpolation is for. Functions are
values, and `fn(x: num) -> num { return x * 2 }` is an expression, so
`xs.map(fn(s: str) -> num { return len(s) })`, `filter` and
`reduce(f, init)` cover the fold patterns without naming throwaway
helpers. Beside them a list carries the ordinary ones. There is `sort`,
which takes `by: fn(o: Order) => o.total` when the elements have no order
of their own and `desc: true` to run the other way,
`reverse`, `first`, `last`, `find`, `contains`, `index_of`,
`any`, `all`, `count`, `unique`, `flatten`, `flat_map`, `chunk`,
`windows`, `pairs`, `stride`, `take`, `drop`, `sum`, `sum_by`, `min`,
`max`, `min_by` and `max_by`, with `join` turning a `str[]` back into one
string and `push` adding to the end in place. `first`, `last`, `find`, `min`, `max`, `min_by` and `max_by`
give a `T?`, because an empty list has an answer and it is `missing`,
and `compact` takes a `T?[]` back to a `T[]` so the emptiness stops
travelling.

```
["a1", "b", "c2"].map(fn(s: str) -> str? => s.search("[0-9]")).compact()
# ["1", "2"], and a str[] rather than a str?[]

let temps = [3, 5, 4, 9]
temps.pairs().map(fn(w: num[]) => w[1] - w[0])  # [2, -1, 5], each step
temps.windows(3)                                # [[3, 5, 4], [5, 4, 9]]

range(0, 10, 2)                                 # [0, 2, 4, 6, 8]
range(10, 0, -2)                                # [10, 8, 6, 4, 2]
range(0, 10).stride(3)                          # [0, 3, 6, 9]
```

`range(n)` counts to `n`, `range(a, b)` from `a`, and a third argument
steps. Counting down wants that step written out, because `range(5, 0)`
is empty here as it is everywhere else, and reversing it on your behalf
would hide the day a computed bound crosses over.

`sort` and `unique` and `chunk` all take a `by`, a function from an
element to the part of it that matters. `unique(by:)` keeps the first of
each key and `chunk(by:)` starts a fresh run wherever the key changes, so
it groups neighbours and wants a sorted list to group globally.

```
let marks = [{id: 1, grade: "a"}, {id: 2, grade: "a"}, {id: 3, grade: "b"}]
marks.unique(by: fn(m: Mark) => m.grade)  # one mark per grade
marks.chunk(by: fn(m: Mark) => m.grade)   # [[1, 2], [3]], a run per grade
```

Every method's signature
lives in `crates/monty-check/src/signatures.txt`, which is what the editor reads for hover
and completion, so the two cannot disagree.

That table is closed, and a `.mt` file cannot add to it. A type that a package
declares does take the package's functions as methods, so `bio.dna("ATG")` has
`translate()`. A program's own helpers chain with `|>` instead, so `input |> parse_machine()` is
`parse_machine(input)`.

Parameters may take
defaults, as in `fn total(base: num, rate: num = 0)`, and callers may
name any argument, `total(100, rate: 0.5)`, the
convention the builtins already use. Destructuring works in `let`,
parameters and `for` loops, so `let {vendor, total} = receipt`,
`let [first, ...rest] = xs` and `for {id, total} in orders` all bind. Record
patterns are open, rename with `field: name`, and `...` gathers the
rest, mirroring the `{...receipt}` spread. Functions and type aliases
take type parameters, so
`fn head[T](xs: T[]) -> T` works over any element type, and
`type Pair[T] = {first: T, second: T}` applies as `Pair[num]`. Inside
the body a `T` is opaque, and every use of a generic function
instantiates it fresh, so one program can call `head` on a `num[]` and
a `str[]` without the two uses touching. A parameter can carry a
bound. `lit` keeps a string argument as the literal type it was written
as, and `ord` is written `fn best[T: ord](xs: T[]) -> T?`. Inside
the body a `T: ord` may be sorted, compared and used as a map key, and a
caller passing a type with no order is refused at the call.

A `Map[K, V]` holds keys against values and a `Set[T]` holds membership,
both mutable and both in the order things first went in. `Map()` and
`Set()` build them, `Set(xs)` starts from a list, `m[k]` reads and
writes, and `len`, `in` and `for` work on either. A map's `get` gives a
`V?` where `m[k]` fails on a missing key, and `has`, `remove`, `keys`
and `values` cover the rest. A set has `add`, `has`, `remove` and
`items`, and `add` returns whether the element was new. The key or the
element needs an order, the same rule that decides what monty can hash,
so a record cannot be one.

```
let counts = Map()
for w in read("book.txt").words() {
  counts[w] = (counts.get(w) ?? 0) + 1
}
counts.keys().max_by(fn(k: str) => counts[k])   # the commonest word

let seen = Set()
xs.filter(fn(n: num) => seen.add(n))            # unique, in one pass
```

### Services and derives

A service names something outside the program, and a layer answers it. A test
provides a different layer, and the code under test stays the same.

```
service Thermometer {
  fn celsius() -> num
}

layer Fixed(degrees: num): Thermometer {
  fn celsius() -> num => degrees
}

fn freezing() -> bool => Thermometer.celsius() <= 0

test "ice below zero" {
  provide Fixed(-4) { assert freezing() }
}
```

Reaching a service that nothing provides is refused before the program runs.

`@derive` writes Monty from a declaration, and `monty expand file.mt` prints what
it wrote. `Csv` reads and writes rows, `Row` keeps records in SQLite, `Gen` makes
up test data, and `Http` and `Cli` put a service on the web or the command line.
The guide covers [services](docs/guide/services.md) and
[derives](docs/guide/derives.md).

### The packages that ship

These are inside the binary, so `use "stats"` works with nothing installed. They
are ordinary monty packages, and `monty doc stats` prints what one offers.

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

`paint(w, h, fn(x, y) => Colour)` makes an image, and `examples/colour.mt` is a
notebook that walks from a hex code to a perceptual picker.

```
use "chroma"

chroma.oklch(colour("#9b51e0"))                    # {l: 0.59, c: 0.21, h: 304.5}
chroma.mix(colour("#fff"), colour("#00f"), 0.5, "oklab")
paint(256, 24, fn(x: num, y: num) => chroma.mix(colour("#f00"), colour("#0f0"), x / 255, "linear"))
```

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

Monty looks beside the file, then in `$MONTY_PATH`, then in any
`monty_packages` directory above the file, then in `~/.monty/monty_packages`,
and last among the packages in the binary. A package is only a directory, so
installing one is putting it in one of those places. A spec starting with `./`
is always a path.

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

The C types are spelling for the marshalling. The monty-facing signature
is ordinary monty. Only `run` and `test` load a library, so linting a
project still runs nothing.
[monty-sqlite](https://github.com/hill/monty-sqlite) is a driver written this
way. The `sqlite` in the binary needs no install, and its rows arrive as `Json`
to convert at the call site:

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
the old-school spelling), `repeat`, `pad_start`/`pad_end`, `lower`,
`upper`, `trim` and `trim_start`/`trim_end` round out the everyday set,
`reverse`, `title`, `chars`, `words`, `contains`, `count`, `find_all` and
`count_matches`
handle the rest of what you reach for daily, `ord` and `chr` reach
character codes, and `round(x, 2)` finally says how many decimals you
meant. `s.count("an")`
counts a substring where `xs.count(f)` counts what a predicate matches,
because a string's elements are the substrings inside it. Data that arrives, rather than rests, is a
`Stream[T]`, a lazy single-use sequence that `for` pulls one element at
a time: `stdin()` yields piped lines until EOF, `tail("server.log")`
follows a file forever, and `watch("inbox/*.jpg")` yields each matching
path once, existing files first. `take(n)` bounds an unbounded stream, and `map`,
`filter`, `take_while`, `drop_while` and `enumerate` are the same lazy
shape, each handing back another stream that pulls nothing until it is
pulled. `collect()` is where laziness ends and a list begins. `len` and
indexing belong to lists. A function containing `yield` is a generator
and returns a `Stream`, lazily, so a transform the methods do not cover
is a three-line function.

```
let words = counting(1)
  .map(fn(n: num) => n * 2)
  .take(4)
  .collect()
```

A list method chain builds a whole list at every step. This builds
nothing until `collect` pulls it. Model calls inside a stream loop hit the ordinary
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

The whole package is monty code in
[`web.mt`](crates/monty-std/packages/web.mt), HTTP/1.1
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
Probability uses mathematical notation. `p(x)` is the probability of
evidence `x`, and `p(x | y)` is the probability of `x` given `y`. The pipe by itself
conditions any distribution, so `mean(d | d > 10)` computes a conditional mean.
This idea comes from
[Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf).

### Media

One method family covers the three types.

```
let img = image("desk.jpg")
img.text()                      # OCR
img.find("mug")                 # regions with evidence, filter with @ 0.8
img.count("mug")                # a distribution over ints, needs a calibrated detector
img.describe()  img.ask("what brand is the laptop?")
img.ask({total: "num", vendor: "str"})   # the record is the schema
img ~ "a tidy desk"             # CLIP similarity
"mug" in img                    # Bernoulli evidence, needs a calibrated detector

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
language client. The server is `monty lsp`, which runs the real parser and
checker, so you get typed hover (`crowd: Dist[num]`), go-to-definition, unknown-name and type
diagnostics with column ranges, and completion. The server checks notebook cells as
one program, so names defined in earlier cells resolve in later ones.

Install by symlinking the folder into `~/.vscode/extensions/tomhill.monty-lang`
and running `bun install` inside it. The notebook kernel runs `monty` from
`monty.command`. In a checkout of this repo it finds `target/release/monty` by
itself.

## Why

The design steals from the papers so you don't have to read them, though you
should. ViperGPT proved the method set, Uncertain\<T\> supplied the
conditionals, Scallop the weighted results, MTP the schema-as-prompt trick,
EvaDB the result cache, and Wolfram Language the discipline of one signature
family and a `missing` value instead of exceptions. The LOTUS and Palimpzest
line of work shows where this goes next, a lazy evaluator that batches and
cascades model calls. That is future work, along with static evidence
annotations.
Design notes with their sources live in [`docs/`](docs/), and the ones for
features nobody has built are in [`docs/proposals`](docs/proposals/). [`docs/mentat.md`](docs/mentat.md) documents
the implemented static service for programs which write programs.
[`docs/proposals/demos.md`](docs/proposals/demos.md) writes programs that
combine these features. Some of them run today.

monty is an experiment, not a tool you should depend on. The fun is in what it
feels like when `"car" in photo` is a sentence the computer can evaluate.
