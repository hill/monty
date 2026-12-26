# Monty in Rust

> Status: every command runs. Tested on macOS only.

Monty is a statically typed language where a guess is never mistaken for a
fact. Images, audio, sequences and tables are native values, and anything
uncertain is a distribution. This document is the contract between the crates.

The Python implementation in `monty/` is the reference. Where this document is
silent, match its behaviour, including its error messages. `tests/golden` holds
recorded output, and `monty test` runs the `test` blocks inside `.mt` files.

## Crates

| Crate | Holds |
|---|---|
| `monty-syntax` | Lexer, parser, syntax tree, formatter |
| `monty-check` | Types, the checker, signatures, effects, derives |
| `monty-vm` | Values, compiler to bytecode, the machine, core methods |
| `monty-std` | Packages in the binary, each a `.mt` file and its native half |
| `monty-cli` | The `monty` command |
| `monty-wasm` | The machine for a browser, which the playground runs |

Data flows one way: source, tree, `Checked`, bytecode, run. The checker writes
its facts against `Expr.id`. The compiler never infers a type.

## What the checker hands over

```rust
pub struct Checked {
    pub types: FxHashMap<NodeId, Ty>,        // every expression, resolved
    pub targets: FxHashMap<NodeId, Ty>,      // the resolved type of each `as`
    pub calls: FxHashMap<NodeId, Callee>,    // what a Call or Method means
    pub coercions: FxHashMap<NodeId, Ty>,    // Json that an annotated let converts
    pub diags: Vec<Diag>,
    pub holes: Vec<HoleFact>,
    pub occs: Vec<Occ>,
}

pub enum Callee {
    Value,                          // call whatever the callee evaluates to
    Builtin(&'static str),
    Method(&'static str),           // a method of a core type
    Function { module: Name, name: Name },  // a package function called as a method
    Op { service: Name, op: Name },
}
```

`Diag` has a line, column, end, message and hint. The checker reports every
mistake in a file at once, and nothing runs until there are none.

## Packages

`use "stats"` looks beside the file, then in `$MONTY_PATH`, then any
`monty_packages` above it, then `~/.monty/monty_packages`, then the packages in
the binary. A shipped package is `crates/monty-std/packages/<name>.mt` and
`crates/monty-std/src/<name>.rs`. The `.mt` file declares each native with
`native fn`, writes everything else in monty, documents every public name with
`##`, and carries its own `test` blocks. The Rust half exports one
`pub static PACKAGE: Package`.

**A package function is a method of the types its package declares.** When `x`
has a type declared by a package, `x.f(a)` means `pkg.f(x, a)`. So
`db.query(sql)` and `seq.translate()` read as they should with no method syntax
to learn. A core type's own methods win.

A package has one function of each name, so two native types cannot both have
`text`. The second is written with its type's name in front, `rna_text(seq: Rna)`,
and `x.text()` finds it when no `text` takes an `Rna`. There is no overloading to
resolve, a function still has one signature, and `bio.rna_text(x)` still works.

## Programs

A file runs from top to bottom. If it declares `fn main()`, `monty run` calls
that afterwards, and its value is what the command shows. `monty test` and `use`
leave `main` alone, so a server or a command-line program can be tested without
starting it. `monty lint` checks the call as well as the function.

## Paths

`read("x.txt")` looks in the working directory. `beside("x.txt")` is the path of
a file next to the module that calls it, wherever the program was started from.

## Missing values and powers

`x?.name` and `x?.call(a)` are `missing` when `x` is, and then `a` is never
evaluated. Each `?.` guards one step, so a chain writes one wherever a value may
be missing. `x?.name = v` is a check error.

`**` is a power. It binds tighter than a minus on its left, so `-x ** 2` is
negative, and it groups from the right. A quantity takes a power written out as
a number, and `(3 as num[m]) ** 2` is a `num[m^2]`. A power with no real answer
stops the program.

`xs.stream()` gives a list to a function that reads a `Stream`.

A record, list or function written out takes the type it is wanted at. That is
how `{name: "a", score: missing}` can fill a slot whose `score` is a `num?`.

## Tables and columns

`Table[T]` holds one typed buffer per field of a record type `T`. `Table(rows)`
builds one from records, `Table({x: [1], y: [2]})` from columns, and `Table()`
is empty. `for`, `len` and `push` work as on a list. `t.mass` is a
`Column[num]`.

`Column[T]` is elementwise. Arithmetic lifts over it and a plain value
broadcasts, the way a `Dist` lifts. A comparison gives a `Column[bool]`, `and`,
`or` and `not` combine those, and `t[mask]` keeps the rows where the mask is
true. `Column(xs)` builds one and `col.list()` gives the list back. Two lists
still join under `+`.

- `t[i].x = v`, `t.x[i] = v`, `t[i] = row` and `t.x = column` write into the
  table. `let r = t[i]` is a copy, so writing to `r` leaves the table alone.
- In `for r in t`, `r.x = v` is a check error, because the write would be lost.
- A column value never changes. `let xs = t.x` keeps its numbers when the table
  is written later, which the shared buffer does by copying on write.
- In `and` and `or` a column goes on the left. `flag and column` is a check
  error, because a lone bool there can settle the answer by itself.
- `if` and `assert` on a `Column[bool]` are check errors. Write `.all()` or
  `.any()`.
- A column over 12 values prints its first 6 and then `... N more`. `rows()`
  and `list()` print in full.
- Two columns of different lengths stop the program. So does a constructor,
  `with` or assignment that would leave a table's columns uneven.
- `mean` of an empty column is an error, and `min` of one is `missing`.
- `mean`, `sd` and `sum` refuse a column or a list that may hold a gap. Nothing
  skips one by itself. `xs.compact()` is the list without them, and says in the
  program that they were left out.
- Column methods are `list`, `map`, `sum`, `mean`, `sd` (over n - 1), `min` and
  `max`, with `any`, `all` and `count` on a `Column[bool]`.
- Table methods are `rows`, `push`, `map` (which gives a Column), `filter`,
  `with(name: column)`, `sort(by:, desc:)`, `group_by`, `take`, `drop`, `chunk`
  and `windows`.
- A mask or a filter that asks for what is there takes the `?` off its type.
  After `t[t.mass != missing]` the masses are a `Column[num]`, and `and` joins
  several such tests. `t.filter(fn(r) => r.mass != missing)` does the same.
  A slot that wants the wider type still gets it. A list drops the `?` from
  bare values alone, because it shares its records.
- `[1, missing]` is a `num?[]`.
- `t[picks]` and `c[picks]`, with a `Column[num]`, pick rows by position.
- `raw as Table[Row]` takes a JSON array of rows, or an object of columns of
  equal length.

The Rust names stay `Type::Col` and `Value::Col`. A program and every message
say `Column`.

## Services

A service names something a program reaches outside itself. A layer answers it.

```monty
service Users {
  fn get(id: num) -> User
}

layer Fixed(name: str): Users {
  fn get(id: num) -> User => {id: id, name: name}
}

fn greet(id: num) -> str => "hello ${Users.get(id).name}"

test "greeting" {
  provide Fixed("Ada") {
    assert greet(1) == "hello Ada"
  }
}
```

Rules:

1. `Users.get(1)` calls the nearest enclosing provider at run time.
2. The checker infers what each function needs. `needs { Users }` is optional,
   and when written it has to list at least what the body reaches. An empty
   `needs {}` is a promise of purity.
3. A program whose top level reaches a service with no provider and no default
   is refused, naming the call path. `service S default L` supplies one.
4. Mentioning a function charges its needs to the mentioner, so passing a
   closure to `map` hides nothing.
5. A layer's `let` bindings run once, when it is provided. A layer may call the
   service it answers, which reaches the provider outside it. That is how a
   logging or caching layer wraps another.
6. The host's own effects are services declared in a prelude: `Fs`, `Net`,
   `Model`, `Clock`, `Proc`, `Random`. Each has a host default, so scripts run
   as before, and a test replaces one with `provide MemFs({...})`.

7. A provider is a promise that nothing goes around it. A native function that
   declares `needs { Fs }` runs only while the host answers `Fs`. Under any
   other provider it either reaches the service through `Host::op`, or it stops
   with `sqlite.open works on the real disk, and Fs is answered by MemFs here`.
   A native that can do more with the real thing than an operation offers asks
   `Host::provided` first. `csv.rows` streams the disk, and reads the whole
   file through any other `Fs`.

8. A layer runs under the services in force where it was provided. A provider
   further in answers the program and leaves the layer alone.

```monty
service Dice {
  fn roll() -> num
}

service Game {
  fn turn() -> num
}

layer Fixed(n: num): Dice {
  fn roll() -> num => n
}

layer Pair: Game {
  fn turn() -> num => Dice.roll() + Dice.roll()
}

test "a game keeps the dice it was laid with" {
  provide Fixed(3) {
    provide Pair {
      provide Fixed(1) {
        assert Dice.roll() == 1
        assert Game.turn() == 6
      }
    }
  }
}
```

9. `MemFs(held)` works on the map it is given, so a program can look at `held`
   for what was written. A record, as in `MemFs({"a.txt": "one"})`, starts a
   map of its own. A layer that is handed a list or a map shares it in the
   same way.
   A package lists the natives that go through `Host::op` in
   `Package::through`, and the machine refuses the rest.

10. A closure keeps the layers in force where it was made. They answer for any
    service its caller does not provide, and a provider in force at the call
    comes first. That is how a test replaces a service under a handler that was
    built earlier. The same goes for a generator, for an operation held as a
    value, and for whatever the closure calls or makes in turn. A handler built
    inside a wrapping layer therefore loses the wrapper when its caller provides
    the same service.

```monty
service Rate {
  fn now() -> num
}

layer Flat(n: num): Rate {
  fn now() -> num => n
}

test "a handler takes its layers with it" {
  let quote = provide Flat(2) { fn(x: num) => x * Rate.now() }
  assert quote(10) == 20
  provide Flat(3) {
    assert quote(10) == 30
  }
}
```

## Media

`image`, `audio` and `video` give values with an extent. An image is a view of a
picture, and a recording or a film is a file with a stretch of time. Size,
pixels, crops and slices are worked out in Rust. Anything that needs judgement
goes to a model, and every such question goes through the service `Model`.

| Method | Operation |
|---|---|
| `img.text()` | `read` |
| `img.find`, `img.count`, `"cat" in img`, and the same on a video's frames | `detect` |
| `~` | `embed`, and `embed_image` |
| `describe` | `describe`, or `ask` about a transcript |
| `ask("...")` | `look`, or `ask` about a transcript |
| `img.ask(T)` | `extract`, with `T` as a JSON schema |
| `audio.text()`, `find`, `in` | `transcribe` |

There is one service and not one for each model. A test then provides one layer
and knows that nothing else answers, and a layer that defines only `detect`
leaves the rest to whatever lies outside it.

1. A detector's score ranks its hits. It becomes a probability only when the
   answer says `calibrated: true`. A layer that leaves the field out has claimed
   nothing, so `count` and `in` refuse its scores and the hits print as
   `score(0.91)`. The host's detector is not calibrated.
2. `via` names who answered, which is the layer or the host's model.
3. ffmpeg takes a video apart in a process of its own, so anything that looks at
   its frames needs `Proc` as well as `Model`. Under a provider of `Proc` it
   stops, by rule 7 of [Services](#services).
4. Files come through `Fs`. Under a provider the bytes go to a temporary file
   that is deleted with the value, since ffmpeg and the models read only files.

The host answers `Model` from two places. OCR, detection, transcription and
embeddings go to a worker process that speaks JSON lines. `monty setup` installs
one, from `crates/monty-vm/src/media/worker.py`, with `uv`. The rest goes to a
model server on this machine, over HTTP.

| Variable | Meaning |
|---|---|
| `MONTY_FAKE=1` | The same made-up answer every time, for a test. |
| `MONTY_WORKER` | Another worker's command, run by `sh`. |
| `MONTY_RUNTIME` | The folder that `monty setup` builds. |
| `MONTY_VLM_URL` | A server that speaks the OpenAI API, as in `http://localhost:8080/v1`. |
| `MONTY_VLM` | The name of the model on that server or on Ollama. |
| `OLLAMA_HOST` | Where Ollama listens. |

With no `MONTY_VLM_URL`, Ollama answers. When only a llama.cpp server on port
8080 is up, that one does.

A worker gets `{"id": 1, "op": "detect", "path": "...", "query": "cat"}` and
replies with the same `id` and a `result` or an `error`. The first request is
`hello`, and the reply names the model behind each op.

```json
{"id": 1, "result": {"models": {"detect": {"id": "mine-3", "name": "mine", "calibrated": true}}}}
```

An answer from the host is kept under `$XDG_CACHE_HOME/monty/results`, or
`~/.cache` without that variable. Its name is a hash of the model's `id`, the
operation, the request and the content that was read. So a crop is known by its
pixels, a renamed file finds its old answer and an edited one does not. Change
the `id` whenever the weights change. A layer's answers are never kept.

A front end reads media through `monty_vm`. `media(&value)` gives the kind,
path, box, time range, label, evidence and words of one value. `encoded(&value)`
gives an image as a PNG or a JPEG. `Program::take_events()` says which model
answered each question since the last call, and whether the answer was computed
or cached.

## Notebooks

[Notebooks](notebook.md) has the file format and the rules. The code is in
`crates/monty-cli/src/notebook`.

| File | Holds |
|---|---|
| `analysis.rs` | What each cell defines and uses, the graph, and identities |
| `book.rs` | One open notebook, with its edits, results and saves |
| `run.rs` | The runner, which owns the engine |
| `bundle.rs` | A value as MIME types and JSON, for an editor |
| `html.rs` | A value as HTML, for the page and the export alike |
| `server.rs`, `page.*` | The browser notebook |

Values are not `Send`, so one thread owns the engine and takes jobs from a
channel. Request threads share only the `Book`, which holds text and drawings.
`Machine::show(&value)` makes the bridge. It returns a `Shown` with the value's
text and an optional `Rich`, and neither refers to the machine.

An object that a package keeps in one of its records can shape how the whole
record is shown, through `Object::rich_holder`. A fit and a posterior do this.

A new kind of value is shown by adding a `Rich` in
`crates/monty-vm/src/rich.rs`, then a branch in `bundle.rs`, `html.rs` and
`editors/vscode/renderer.js`.

An interrupt ends the running cell between two instructions. A call that is
waiting on a model or a process is told to give up.

## Images that are measured

`imaging` holds one `f64` for each pixel in a `Plane`, a mask as `Bits` and
numbered objects as `Marks`. Each is a native value inside a record that also
has the width, the height and `pixel`, the size of a pixel. That record is
`Grey[U]`, where `U` is the type of a length. The checker therefore follows the
unit through every filter and measurement, and the Rust half works in pixels
throughout. `Grey[num]` has no scale.

1. Every value of a `Plane` is finite. `Plane::new` refuses the rest, so nothing
   after it has to ask.
2. A length in pixels that comes out within 1e-9 of a whole number is that number,
   so a radius of 0.3 over a pixel of 0.1 is 3.
3. Results do not depend on how many threads there are.
4. `crates/monty-std/src/imaging/testdata/make.py` writes what scipy and OpenCV
   answer, and the tests compare with that.
5. `Image.save` and `imaging.save` need the real disk, since `Fs` writes only
   text. Under a provider of `Fs` they stop. Reading goes through `Fs.read_bytes`.

A package makes an `Image` with `monty_vm::picture` and reads one with
`monty_vm::pixels`.

## Types that follow the value

1. A type may hold itself through `?`, a list, a map or a table, and two types
   may hold each other. `type A = {x: A}` is refused, because no value of it
   could be finished. A value that holds itself prints as `...` where it comes
   round again, and has no Json.

```monty
type Person = {name: str, boss: Person?}

fn rank(p: Person) -> num {
  let n = 0
  let above = p.boss
  while above != missing {
    n = n + 1
    above = above.boss
  }
  return n
}

test "the top has no boss" {
  let top: Person = {name: "Ada", boss: missing}
  assert rank({name: "Bo", boss: top}) == 1
}
```

2. A test or an assignment narrows a name that may be missing. An assignment is
   judged by the declared type, and one that puts `missing` back ends what was
   known. What both branches of an `if` prove holds after it. So does what an
   `assert` checked, since a failed one goes no further. `assert fails` proves
   nothing.
3. A record literal is built as the type it is wanted at. It may leave out a
   field that has a default, as long as it has no field the type lacks, and it
   becomes a `Map` where one is wanted. `Checked::built` says which.
4. A name declared without a type keeps the wide one. `let j = {state: "a"}`
   does not fit `state: "a" or "b"`, because `j.state` can change before it is
   used. The message gives the annotation to write.
5. The default of `??` may fall outside a constraint, and the result is then the
   base type. In `"${x ?? "none"}"` both sides only print, so any two types do.
6. Two `where` constraints that read the same are the same.
7. Local functions declared side by side can call each other, if each one called
   above its declaration has its return type written.
8. A type parameter may be bounded. `ord` is a type with an order, `lit` one
   written-out string, and `nums` a `num[]` or a `Column[num]`. `numeric` is a
   number, or a distribution or a column of them, and a parameter bounded by it
   may be the return type too. `math.log(t.mass)` is therefore a column. A lone
   number beside a column pairs with every value. The native half goes through
   `Host::each`. Passed on as a value, as in `xs.map(math.log)`, such a function
   takes a number.
9. A module that does not check is one error in the file that uses it.
10. A proof ends when something may undo it. Writing `r.v` ends what is known of
    the field `v` of every record, because `r` may be another name for the same
    one. A call ends whatever the function can write, and calls inside it count.
    A builtin, a package's native function and a function that writes no such
    field leave every proof standing. A function value nobody can see ends them
    all. A write whose value is there ends no proof that one is there.
11. An operation writes what the layers in sight can write, in this file and in
    the modules it uses. A function in a package, or in a session, may be called
    where a layer it cannot see answers. So an operation called there ends every
    proof about a field, unless a `provide` around the call lays the layer.
12. A function's body has only the proofs that nothing in the file ever undoes,
    since it runs later. A record whose field was tested has its declared type
    wherever it is passed or kept. `{...q}` is a copy that keeps what was found.
13. A list under a `where` refuses `push`, and refuses a write to an item unless
    the constraint reads only `len(it)`. A name or a field with a plain list type
    refuses the list too. A call takes it, as long as the function only reads.
    The checker follows what each function does with a parameter, through other
    names, loops, closures and the calls it makes. A function that changes the
    list, keeps it or gives it back is refused, and the hint is to pass a copy,
    `xs[:]`. So is one nobody can see into, which is a function held in a value
    or passed as an argument, and any operation. A native function works on its
    own copy.
14. A constraint that reads the fields beside it belongs to the whole record. With
    `{lo: num, hi: num where it > lo}`, neither field can be assigned by itself.
    Build the record again with `s = {...s, lo: 2} as Span`, which judges it.
    Out of the record `hi` is a plain `num`. A second name that would forget the
    rule is refused. A list, a map or a row taken out of the record, by a
    pattern, a loop or a spread, is still part of it.

    A call may lend the record to a parameter without the rule, such as
    `{lo: num, hi: num}`, and so may a record that holds a constrained list or
    number, and a list of such records. The function may read all of it and
    change the fields no rule speaks of. One that changes `lo` or `hi`, keeps the
    record or gives it back is refused as in rule 13, and the hint is to pass
    `{...s}`. The checker knows which field is written only on the record that
    was passed. Inside a list of records, a write to any field counts.
15. A spread copies the fields its type lists and no others, so a record's extra
    fields never replace the ones beside it. A type parameter cannot be spread.
    Where the type is unknown, every field is copied.
16. A layer uses the operation's parameter names. It may rename one that no other
    parameter shares a type with, and a leading underscore marks one it ignores.

## Raw text

A string that opens with `"""` holds what stands before the next `"""`, with no
escape and no `${`. A run of quotes closes it at its last three, so a text may
end in a quote. A line break after the opening quotes is not part of the text,
and neither is a last line that holds only the closing ones. The indentation of
that line comes off the lines above, as far as they all share it, so the shape
of a pasted block survives. A `\r\n` in the file reads as `\n`.

The lexer gives the parser an ordinary string, so a raw one works wherever a
string does. The formatter copies its source. `lexer::raw_end` says where one
stops, and the cell splitter, the prompt, the editor service and the notebook
all ask it.

## Lists and order

1. A method that takes a function walks the elements there were when it began,
   and so does `for`. The function or the loop's body may push to the list or
   the table, and those are left for the next time. It
   reads each element as it gets there, so it sees one that was replaced. No
   method shortens a list, and if a list were shorter the walk would end early.
2. `Table(rows)` has the columns the type of `rows` names and no others, in the
   order the first row has them. Where the type is a parameter, the first row
   decides.
3. A value that is not a number sorts after every number, and first with
   `desc`. `min`, `max`, `min_by` and `max_by` give it back wherever it stands,
   so a bad value is not lost.
4. `xs.zip(ys)` and `m.items()` give pairs, for `for (x, y) in ...`. `zip`
   refuses two lists of different lengths. `xs.enumerate()` gives `{at, value}`
   as a stream's does.
5. `mean` and `sd` take a list, a column or a distribution. For data `sd`
   divides by n - 1, and both give the number `stats` gives, to the last bit.
6. `d.map(f)` calls `f` on every sample of a distribution, and the answer stays
   paired with `d`. A sample the evidence ruled out is never handed to `f`, so
   `(d | d > 0).map(math.log)` works.
7. A map key, a set element or a group's key has an order or is a `bool`, and so
   does what `sort(by:)` sorts on, with false first. `<`, `min_by` and a plain
   `sort` refuse a `bool`.
8. `a to b`, `uniform` and `gauss` refuse an end, a centre or a spread that is
   not finite, on the line that makes the distribution.

## Derives

`@derive(Name, ...)` above a type or service writes monty source, checked like
any other. `monty expand file.mt` prints it. The generated functions live under
the name they derive from.

| Derive | On | Gives |
|---|---|---|
| `Row` | type | `T.create(db)`, `insert`, `insert_all`, `all`, `find`, `where` over sqlite |
| `Csv` | type | `T.read_csv(path)`, `T.write_csv(path, rows)` |
| `Args` | type | `T.parse(args)`, with `--help` from the doc comments |
| `Gen` | type | `T.gen() -> Dist[T]`, respecting `where` constraints |
| `Http` | service | `S.serve(port)`, `S.handle(request)`, `S.client(url)`, `S.openapi()` |
| `Cli` | service | `S.cli(args)`, one subcommand per operation |

`Http` reads `@get("/users/{id}")`, `@post`, `@put` and `@delete` on operations.
A path parameter fills the argument of that name, a record argument is the JSON
body, and the rest are query parameters. The types validate all of it, and a
request that does not fit is a 400 listing every issue. `S.client(url)` is a
layer, so a caller cannot tell a remote service from a local one.

`monty_derive::parse` is how the loader and the CLI read a file. It puts what
each derive wrote into the tree as a `StmtKind::Module`, straight after the
declaration. The module's body sees the file's own types, services and layers,
its public names are reached through the declaration's name, and every error
inside it is reported at the `@derive` line. On a service, an operation wins
over a derived name.

A test may loop over a distribution. `test "round trips" for o in Order.gen()`
runs 100 seeded samples and reports the smallest failure it can shrink to.

## Evidence in science

A sequencer's base call is a guess with a stated error, which is what `Dist` and
`@` are for. `bio` carries quality through. A genotype is a
`Dist[Genotype]`, so a program cannot treat a variant as called without
writing the confidence it needs. A p-value is an ordinary number, and every test
in `stats` returns its effect size and interval beside it.

`d.quantile(p)`, `d.median()` and `d.interval(0.9)`, which gives
`{low, high}`, read a `Dist[num]`. A known number fits where one is wanted and
has no spread, and `gauss(1, 0)` is the number 1.

A record of guesses is one guess. `let p: Dist[P] = {a: gauss(0, 1), b: 1 to 2}`
makes a `Dist[P]`, `p.a` is the guess that went in, and the parts stay paired.
`Sampler::Joint` holds it. Whether a `Dist[T]?` is `missing` is a plain bool.

## Mechanisms

`solve`, `fit` and `infer` call a program's function thousands of times and want
its slopes as well as its values. They get both by recording it.

`Host::trace` runs the function once on `Value::Sym`, a number that writes down
what is done to it. The result is a `Tape` of steps, in
`crates/monty-vm/src/trace.rs`. `crates/monty-std/src/kernel.rs` runs a tape over
plain numbers, over dual numbers for slopes forwards, and backwards for the
gradient of one number. A tape holds no program values, so threads can share it.

1. A comparison in the function is a guard on the tape. Numbers that go the
   other way miss, and the function is recorded again for that way. A function
   that keeps finding new ways is called plainly from then on.
2. Anything a tape cannot repeat ends the recording. That is a print, a random
   draw, a slider, an operation, or a write to something from outside. The
   function is then called each time, and its slopes are central differences.
3. An error while recording is not reported. The plain call that follows gives it
   on its own line.
4. `solve.ode`, `solve.root` and `solve.integral` inside a function being recorded
   become one block on its tape, with a tape of their own.
5. A native works on recorded numbers through `Host::each`, which also takes a
   column, a distribution or a plain number. `Host::each_by` names the rule for
   the slope. A native without a rule is not recorded.

The families in `crates/monty-std/src/families.rs` each give a draw, a log density
and the slopes of that density. `gauss`, `uniform` and `a to b` have theirs in the
same place. A prior or a likelihood needs a value whose family is known, which
arithmetic on a `Dist` loses.

- `fit` starts from several places and keeps the best end. Its intervals come from
  profile likelihoods. A parameter whose profile never rises is not pinned down,
  and then `params` is missing.
- `infer` runs the no-U-turn sampler with Stan's warm-up, one thread for each
  chain. A chain that meets a way no tape covers asks the main thread to record
  it. Each chain has a generator of its own, seeded from `Host::random`, so the
  answer does not depend on the threads. `params` is missing when R-hat is above
  1.05, when a chain's draws are worth fewer than 25 each, or when more than 1% of
  the draws diverged.
- `cause` uses the adjustment criterion, which finds every valid set. Standard
  errors come from the influence of each row.

No native type may be generic, so a generic result is a record with the native
object in a field that starts with `_`. Nothing in the checker ties the units of a
state to those of its rates, so `solve.ode` compares only their names.

## Numbers

A number is an `f64`. Whole numbers are exact to 2^53, which covers any genomic
position. Literals may carry an exponent, `1e-6`, or separators, `3_200_000_000`.

`^` is exclusive or. Beside a number written out it is a check error, because
most who write `x ^ 2` mean `x ** 2`. Two names still take it.

### Units

`num[m/s^2]` is a number with a unit. `*` and `/` combine units, and `+`, `-`,
`%` and the comparisons want the same one on both sides. A number written out
takes its unit from an annotation, `0` fits any unit, and `as` puts one on or
takes one off. An estimate takes it too, `let far: Dist[num[m]] = 20 to 40`.
`x > 9.7` is refused where `x` has a unit, for the reason an argument is. The
unit is out of sight on that line, which is where degrees pass for radians.
`docs/robotics.md` on the `soa-tables` branch has the full rules
and `tests/units.mt` there is the shared test.

A unit exists only in the checker. The types in `Checked` have units erased to
`num`, so the compiler still sees one number type. Hovers and messages keep
them.

A message calls a record by the generic type it is an instance of, as in
`Grey[num[um]]`. A package function whose first parameter is one instance, such as
`Grey[num]`, is a method of that instance alone.

A type parameter bounded `[F: lit]` keeps a string argument as its literal
type. A package's generic type applies as `robot.Pose["base", "tool"]`.
`json as Map[str, T]` converts an object. An `as` inside a package resolves its
types in that package.

## In a browser

`just site-wasm` builds `monty-wasm` for `wasm32-unknown-unknown`. The module is
7.8 MB, and 1.7 MB as Brotli sends it. It exports plain functions, so nothing
generates a binding, and `www/src/lib/machine.mjs` is all the JavaScript that
runs it. The playground keeps it in a web worker and ends the worker to stop a
program.

`monty-vm` and `monty-std` have a `native` feature, on by default, for what a
browser cannot do. Without it `host.rs` gives way to `browser.rs`, which has the
same functions. A package reads and writes files through `monty_vm::disk`, which
is `std::fs` or a map in memory.

| Service | In a browser |
|---|---|
| `Fs` | Held in memory for as long as the page. Saving an image is refused. |
| `Clock`, `Random` | The page's own |
| `Net`, `Model`, `Proc` | Refused with a message that names the service, unless the program provides a layer |

SQLite, `foreign` blocks and LeRobot datasets are refused too. Every `Wire` and
`Socket` method a package calls needs its twin in `browser.rs`, and `just
site-wasm` fails when one is absent. A package that uses threads goes through
`rayon`, which falls back to one.

## The website

`www/` takes what it says of the language from the binary. `just site-data`
writes `www/src/data` from `monty doc --json`, and `monty doc --json builtins`
gives the names that need no import. `monty hints` prints what each name in a
program is, as JSON, which is where the hovers come from.

`just editor-words` writes the word lists in `editors/` from the lexer and the
checker, and a test fails when they fall behind. Another runs every program in
`docs/guide` and compares its output with the page. `just site-test` runs the
same programs on the module the browser gets.

## Agents

`monty mentat`, `monty ask` and `monty diff` answer questions about a program, and
`monty mcp` serves them to an agent with tools that run code. [`mentat.md`](mentat.md)
is the protocol. It is at version 2 here, because what a function `needs` is part of
its interface.

`Loader::within` checks source nobody has vouched for. It reads no module outside
the root it is given, apart from installed packages.

## Working rules

- Match the reference for existing behaviour. Improve on it only where this
  document says so.
- No `unwrap` on anything a program or a file can cause. A user sees a monty
  error with a line, never a panic.
- Comments say why the code has its shape. They never mention the Python
  version, a change, or a plan.
- Every algorithm in `stats`, `bio`, `imaging`, `solve`, `fit`, `infer` and `cause`
  is tested against a value from a published table or a reference implementation,
  named in the test.
