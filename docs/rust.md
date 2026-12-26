# Monty in Rust

> Status: every command runs. Tested on macOS only.

Monty is a statically typed language designed so that an uncertain estimate is never mistaken for a confirmed fact. Images, audio, sequences and tables are built-in value types, and uncertain values are represented as distributions. This document specifies the contract between the Rust crates in the workspace.

The `tests/golden` directory stores recorded output, including error messages, and `monty test` runs the `test` blocks inside `.mt` files.

## Crates

| Crate | Holds |
|---|---|
| `monty-syntax` | Lexer, parser, syntax tree, formatter |
| `monty-check` | Types, the checker, signatures, effects, derives |
| `monty-vm` | Values, compiler to bytecode, the machine, core methods |
| `monty-std` | Packages in the binary, each a `.mt` file and its native half |
| `monty-cli` | The `monty` command |
| `monty-wasm` | The machine for a browser, which the playground runs |

Data flows in one direction: source text is parsed into a syntax tree, type-checked into a `Checked` result, compiled to bytecode, and executed on the VM. The checker records its facts against `Expr.id`, which allows the compiler to avoid inferring types.

## What the checker produces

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

Each `Diag` contains a line, column, end position, message and hint. The checker reports every error in a file at once, and the VM will not execute the program until zero errors remain.

## Packages

When a file writes `use "stats"`, Monty searches beside the importing file first, then in `$MONTY_PATH`, then in any `monty_packages` directory above the file, then in `~/.monty/monty_packages`, and finally in the packages compiled into the binary. A shipped package consists of `crates/monty-std/packages/<name>.mt` and `crates/monty-std/src/<name>.rs`. The `.mt` file declares each native function with `native fn`, implements the remaining logic in Monty, documents every public name with `##`, and includes its own `test` blocks. The Rust file exports a single `pub static PACKAGE: Package`.

**A package function acts as a method on the types that its package declares.** When `x` has a type declared by a package, `x.f(a)` resolves to `pkg.f(x, a)`. This convention lets calls like `db.query(sql)` and `seq.translate()` read naturally without introducing separate method syntax. Built-in methods on core types take precedence over package functions.

Because each package can define only one function per name, two native types in the same package cannot both define a function called `text`. You instead prefix the second function with its type name, such as `rna_text(seq: Rna)`. Calling `x.text()` finds `rna_text` when no `text` function accepts an `Rna`. This avoids overloading entirely: every function keeps a single signature, and `bio.rna_text(x)` continues to work.

## Programs

A file executes from top to bottom. If the file declares `fn main()`, `monty run` calls `main` afterwards and prints its return value. Both `monty test` and `use` skip `main`, which lets you test a server or command-line program without starting it. `monty lint` checks both the `main` function and the implicit call to it.

## Paths

`read("x.txt")` resolves its path relative to the current working directory. `beside("x.txt")` returns the path to a file next to the module that calls it, regardless of where you launched the program.

## Missing values and powers

`x?.name` and `x?.call(a)` evaluate to `missing` when `x` is `missing`. In that case, `a` is never evaluated. Each `?.` operator guards a single step, meaning a chain must include `?.` at every point where a value might be `missing`. Writing `x?.name = v` is a check error.

`**` is the exponentiation operator. It binds tighter than a unary minus on its left (meaning `-x ** 2` is negative) and is right-associative. A number with a unit accepts a literal exponent: `(3 as num[m]) ** 2` produces a `num[m^2]`. Raising a value to a power that has no real result stops the program.

`xs.stream()` converts a list into a `Stream` for functions that expect one.

A record literal, list literal, or function literal inherits its expected type from context. That allows `{name: "a", score: missing}` to fill a slot whose `score` field has type `num?`.

## Tables and columns

`Table[T]` stores one typed buffer for each field of a record type `T`. You can construct one from records with `Table(rows)`, from columns with `Table({x: [1], y: [2]})`, or create an empty table with `Table()`. Loops (`for`), `len`, and `push` behave as they do on lists. Accessing a field such as `t.mass` produces a `Column[num]`.

`Column[T]` operates elementwise. Arithmetic lifts across the column and broadcasts scalar values, following the same rules as `Dist`. Comparisons produce a `Column[bool]` that you can combine with `and`, `or`, and `not`. Indexing with `t[mask]` keeps only the rows where `mask` is true. `Column(xs)` constructs a column from a list, and `col.list()` converts it back. The `+` operator on two lists still concatenates them.

- `t[i].x = v`, `t.x[i] = v`, `t[i] = row`, and `t.x = column` mutate the table directly. By contrast, `let r = t[i]` makes a copy, meaning edits to `r` do not modify the table.
- Inside `for r in t`, assigning to `r.x = v` is a check error because the edit would be lost on the copied row.
- Column values are immutable. If you write `let xs = t.x` and later mutate `t`, `xs` retains its original values through copy-on-write on the shared buffer.
- In `and` and `or` expressions, the column must appear on the left. `flag and column` is a check error because a plain boolean on the left could short-circuit and determine the result alone.
- Passing a `Column[bool]` directly to `if` or `assert` is a check error. Call `.all()` or `.any()` instead.
- A column with more than 12 values prints its first 6 values followed by `... N more`. `rows()` and `list()` print all values in full.
- Operations on two columns of different lengths stop the program. Constructors, `with`, and column assignments that would create uneven column lengths also stop the program.
- Calling `mean` on an empty column raises an error, while `min` returns `missing`.
- `mean`, `sd`, and `sum` reject columns or lists that may contain `missing` values because Monty never skips gaps silently. Call `xs.compact()` to remove missing values explicitly.
- Column methods are `list`, `map`, `sum`, `mean`, `sd` (dividing by n - 1), `min`, and `max`, plus `any`, `all`, and `count` on `Column[bool]`.
- Table methods are `rows`, `push`, `map` (which returns a `Column`), `filter`, `with(name: column)`, `sort(by:, desc:)`, `group_by`, `take`, `drop`, `chunk`, and `windows`.
- A mask or filter that checks for presence removes `?` from the resulting type. After `t[t.mass != missing]`, the masses have type `Column[num]`, and `and` combines multiple presence checks. `t.filter(fn(r) => r.mass != missing)` works the same way. If a surrounding slot expects the wider optional type, it still accepts the narrowed one. Lists drop `?` only from bare values because lists share their record elements.
- `[1, missing]` has type `num?[]`.
- `t[picks]` and `c[picks]`, where `picks` is a `Column[num]`, select rows by index.
- `raw as Table[Row]` accepts either a JSON array of rows or a JSON object of equal-length columns.

The Rust types remain `Type::Col` and `Value::Col`, while Monty source code and every error message use the name `Column`.

## Services

A service declares an external dependency that a program relies on. A layer supplies an implementation for that service.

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

1. `Users.get(1)` dispatches to the nearest enclosing provider at runtime.
2. The checker infers the services that each function needs. Writing `needs { Users }` is optional; when present, it must list at least every service that the function body reaches. An empty `needs {}` asserts that the function is pure.
3. If the top level of a program reaches a service that has neither a provider nor a default, the checker rejects the program and prints the call path. You can supply a default with `service S default L`.
4. Referencing a function transfers its service needs to the caller, preventing a closure passed to `map` from hiding effects.
5. A layer's `let` bindings evaluate once, when the layer is provided. A layer may call the service that it implements, which forwards the call to the enclosing provider outside it. This lets you build logging or caching layers that wrap existing providers.
6. Built-in host effects are declared as services in the prelude: `Fs`, `Net`, `Model`, `Clock`, `Proc`, and `Random`. Each has a default host implementation that lets scripts run normally, while tests can substitute alternatives such as `provide MemFs({...})`.
7. A provider guarantees that no code bypasses it. A native function that declares `needs { Fs }` runs directly only when the host provides `Fs`. Under any other provider, the native function must either call the service through `Host::op` or stop with an error such as `sqlite.open works on the real disk, and Fs is answered by MemFs here`. A native function that has a faster path on the real resource checks `Host::provided` first. For example, `csv.rows` streams directly from disk, and falls back to reading the whole file through any other `Fs` provider.
8. A layer executes under the services that were active where it was provided. A provider installed further inside the block applies to the program body without changing what the layer itself calls.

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

9. `MemFs(held)` mutates the map that you pass in, letting a program inspect `held` afterwards for written files. Passing a record literal such as `MemFs({"a.txt": "one"})` allocates a fresh map internally. Any layer that receives a list or map shares it in the same way. A package lists the native functions that route through `Host::op` in `Package::through`, and the VM refuses to run the rest under a custom provider.
10. A closure captures the layers that were active where it was created. Those captured layers handle any service that the caller does not provide, while a provider active at the call site takes precedence. This allows a test to override a service used by a handler that was constructed earlier. The same rule applies to generators, operations stored as values, and anything else that the closure calls or creates. As a consequence, a handler created inside a wrapping layer loses that wrapper when the caller provides the same service.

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

`image`, `audio`, and `video` construct values that carry spatial or temporal bounds. An image is a view onto a picture, while an audio recording or video is a file paired with a time range. Dimensions, pixels, crops, and slices are computed directly in Rust. Any operation that requires model judgement routes through the `Model` service.

| Method | Operation |
|---|---|
| `img.text()` | `read` |
| `img.find`, `img.count`, `"cat" in img`, and the same on a video's frames | `detect` |
| `~` | `embed`, and `embed_image` |
| `describe` | `describe`, or `ask` about a transcript |
| `ask("...")` | `look`, or `ask` about a transcript |
| `img.ask(T)` | `extract`, with `T` as a JSON schema |
| `audio.text()`, `find`, `in` | `transcribe` |

Monty uses a single `Model` service rather than one service per model type. Because of this, a test can provide a single layer and be certain that no other model runs, and a layer that overrides only `detect` delegates the remaining operations to an enclosing provider.

1. A detector's score only ranks its detections. It is treated as a probability only when the response sets `calibrated: true`. If a layer omits that field, `count` and `in` reject the scores and detections print as `score(0.91)`. The default host detector is not calibrated.
2. `via` identifies the provider that produced a result, whether a custom layer or a host model.
3. Because ffmpeg decodes video frames in a separate subprocess, inspecting video frames requires both `Proc` and `Model`. Under a custom `Proc` provider, these operations stop according to rule 7 of [Services](#services).
4. Media files are read through `Fs`. Under a custom `Fs` provider, Monty writes the bytes to a temporary file that is deleted when the value is dropped, because ffmpeg and the models only accept file paths.

The host handles `Model` requests using two backends. OCR, detection, transcription, and embeddings run in a worker process that communicates over JSON lines. `monty setup` installs this worker from `crates/monty-vm/src/media/worker.py` using `uv`. All other model operations go over HTTP to a local model server.

| Variable | Meaning |
|---|---|
| `MONTY_FAKE=1` | The same made-up answer every time, for a test. |
| `MONTY_WORKER` | Another worker's command, run by `sh`. |
| `MONTY_RUNTIME` | The folder that `monty setup` builds. |
| `MONTY_VLM_URL` | A server that speaks the OpenAI API, as in `http://localhost:8080/v1`. |
| `MONTY_VLM` | The name of the model on that server or on Ollama. |
| `OLLAMA_HOST` | Where Ollama listens. |

If `MONTY_VLM_URL` is unset, Monty uses Ollama by default. When Ollama is unavailable and a llama.cpp server is listening on port 8080, Monty uses that server instead.

A worker receives requests such as `{"id": 1, "op": "detect", "path": "...", "query": "cat"}` and replies with the matching `id` and either a `result` or an `error`. The first request sent is `hello`, and the reply identifies the model backing each operation.

```json
{"id": 1, "result": {"models": {"detect": {"id": "mine-3", "name": "mine", "calibrated": true}}}}
```

Host responses are cached under `$XDG_CACHE_HOME/monty/results` (or `~/.cache/monty/results` if `$XDG_CACHE_HOME` is unset). Cache keys hash the model's `id`, the operation name, the request parameters, and the actual content read. This means a crop is keyed by its pixels, a renamed file hits its previous cache entry, and an edited file misses it. Update the model's `id` whenever its weights change. Responses from custom layers are never cached.

Front ends read media values through `monty_vm`. `media(&value)` returns a value's kind, path, bounding box, time range, label, evidence score, and words. `encoded(&value)` returns an image as PNG or JPEG bytes. `Program::take_events()` reports which model produced each result since the previous call and whether it was freshly computed or served from cache.

## Notebooks

[Notebooks](notebook.md) documents the file format and user-facing rules. The implementation lives in `crates/monty-cli/src/notebook`.

| File | Holds |
|---|---|
| `analysis.rs` | What each cell defines and uses, the graph, and identities |
| `book.rs` | One open notebook, with its edits, results and saves |
| `run.rs` | The runner, which owns the engine |
| `bundle.rs` | A value as MIME types and JSON, for an editor |
| `html.rs` | A value as HTML, for the page and the export alike |
| `server.rs`, `page.*` | The browser notebook |

Because runtime values are not `Send`, one dedicated thread owns the engine and receives jobs over a channel. HTTP request threads share only the `Book`, which stores source text and rendered output. `Machine::show(&value)` bridges the two sides by returning a `Shown` value that holds the text representation and an optional `Rich` payload, neither of which references the machine.

A native object stored inside a package record can control how the enclosing record is displayed by implementing `Object::rich_holder`. Both `fit` results and `infer` posteriors use this hook.

To display a new kind of value, add a `Rich` variant in `crates/monty-vm/src/rich.rs`, then add matching rendering branches in `bundle.rs`, `html.rs`, and `editors/vscode/renderer.js`.

An interrupt stops a running cell between VM instructions. If a call is currently blocked waiting on a model or subprocess, the runtime signals it to cancel.

## Images that are measured

The `imaging` package stores one `f64` per pixel in a `Plane`, a boolean mask in `Bits`, and numbered connected components in `Marks`. Each of these is a native value stored inside a record alongside the width, height, and `pixel` (the physical size of one pixel). That record has type `Grey[U]`, where `U` is the length unit. The checker propagates that unit through every filter and measurement, while the Rust implementation operates solely in pixels. `Grey[num]` represents an unscaled image.

1. Every pixel in a `Plane` is guaranteed to be finite. `Plane::new` rejects non-finite values at construction time, removing the need for downstream code to check for them.
2. Any length in pixels that falls within 1e-9 of a whole number rounds to that whole number. For example, a radius of 0.3 divided by a pixel size of 0.1 becomes exactly 3.
3. Results are deterministic and do not depend on the thread count.
4. `crates/monty-std/src/imaging/testdata/make.py` records reference outputs from scipy and OpenCV, and the Rust tests compare against those values.
5. `Image.save` and `imaging.save` require the real filesystem because `Fs` writes only text. Both stop under a custom `Fs` provider. Reading images goes through `Fs.read_bytes`.

Packages construct an `Image` with `monty_vm::picture` and read one with `monty_vm::pixels`.

## Types that follow the value

1. A type may refer to itself through `?`, a list, a map, or a table, and two types may be mutually recursive. `type A = {x: A}` is rejected because no finite value of that type could be constructed. Self-referential runtime values print as `...` where a cycle occurs and cannot be converted to `Json`.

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

2. A condition or an assignment narrows a variable whose type may be `missing`. Assignments are checked against the variable's declared type, and assigning `missing` back clears the narrowing proof. Facts proven on both branches of an `if` remain valid after the `if`. Facts proven by an `assert` also remain valid because a failed assertion halts execution. `assert fails` proves nothing.
3. A record literal is constructed according to its expected type. It may omit fields that have defaults as long as it contains no unexpected fields. When a `Map` is expected, the literal produces a `Map`. `Checked::built` records which representation was chosen.
4. A variable declared without a type annotation receives the wider type. For example, `let j = {state: "a"}` does not satisfy `state: "a" or "b"` because `j.state` could be reassigned before it is read. The diagnostic suggests the annotation to add.
5. The fallback expression of `??` may fall outside a `where` constraint; when it does, the result widens to the base type. Inside string interpolation like `"${x ?? "none"}"`, both sides are only formatted for display, so any two types are accepted.
6. Two `where` constraints with identical text are treated as the same type.
7. Local functions declared next to each other may call one another mutually, provided that any function called before its declaration declares an explicit return type.
8. Type parameters may carry bounds. `ord` matches any ordered type, `lit` matches a string literal type, and `nums` matches either `num[]` or `Column[num]`. `numeric` matches a number, a distribution of numbers, or a column of numbers, and a parameter bounded by `numeric` may also serve as the return type. This allows `math.log(t.mass)` to return a `Column`. When a scalar number appears beside a column, it pairs with every element. Native functions implement this through `Host::each`. When passed as a first-class value (as in `xs.map(math.log)`), such a function accepts a plain `num`.
9. If an imported module fails to type-check, the importing file reports a single error.
10. A narrowing proof is invalidated whenever code might undo it. Writing to `r.v` clears proofs about the field `v` on every record because `r` might alias another variable. A function call clears proofs for any field that the function (or anything that it calls) might write. Builtins, native package functions, and functions that write no relevant field preserve all existing proofs. Calling a function value whose body the checker cannot inspect clears every proof. Writing a non-missing value never clears a proof that a field is present.
11. A service operation can write whatever fields the visible layers in the current file and its imports can write. However, a function inside a package or an interactive session may be called where an unknown layer handles the service. In that context, calling an operation clears every field proof unless an enclosing `provide` binds the layer explicitly.
12. Inside a function body, the only active proofs are those that nothing in the file can ever undo, because the function may be called at a later time. A record whose field was narrowed keeps its declared type whenever it is passed or stored. Copying it with `{...q}` preserves the narrowed field types.
13. A list constrained by a `where` clause rejects `push` and rejects element assignment unless the constraint inspects only `len(it)`. Assigning such a list to a variable or field with an unconstrained list type is also rejected. You may pass the list to a function that only reads it. The checker tracks how each function uses its parameters across aliases, loops, closures, and nested calls. If a function mutates, stores, or returns the list, the call is rejected with a hint to pass a copy (`xs[:]`). Calls to uninspectable functions (such as function values or parameters) and service operations are likewise rejected. Native functions always receive their own copy.
14. A `where` constraint that references sibling fields belongs to the whole record. Given `{lo: num, hi: num where it > lo}`, neither `lo` nor `hi` can be reassigned individually. Instead, rebuild the record with `s = {...s, lo: 2} as Span`, which re-checks the constraint. Once extracted from the record, `hi` has the plain type `num`. Creating an alias that would drop the constraint is rejected. Lists, maps, or rows extracted from the record through patterns, loops, or spreads remain tracked as part of it.

    A call may lend the record to a parameter without the constraint (such as `{lo: num, hi: num}`). The same lending rule applies to records that hold a constrained list or number, and to lists of such records. The called function may read all fields and mutate any field that no constraint mentions. If it mutates `lo` or `hi`, stores the record, or returns it, the call is rejected as in rule 13 with a hint to pass `{...s}`. Field-level write tracking applies only to the record passed directly; inside a list of records, a write to any field counts.
15. Record spread copies only the fields listed in the source's static type. Extra runtime fields on the record are never copied into neighbouring fields. A type parameter cannot be spread. When the source type is unknown, every field is copied.
16. A layer implements operations using the operation's parameter names. It may rename a parameter when no other parameter shares its type, and a leading underscore marks an ignored parameter.

## Raw text

A string literal starting with `"""` contains everything up to the next `"""`, with no escape processing and no `${` interpolation. A run of more than three closing quotes closes the literal at the last three quotes, allowing text to end with a quote character. A newline immediately after the opening quotes is stripped, as is a trailing line that contains only the closing quotes. Any common leading indentation shared by all lines above the closing quotes is also stripped, which preserves the formatting of indented blocks. `\r\n` line endings in the source are normalised to `\n`.

The lexer emits a normal string token to the parser, which lets raw strings work anywhere ordinary strings are valid. The formatter copies raw string source text verbatim. `lexer::raw_end` finds the closing delimiter, and the cell splitter, prompt, editor service, and notebook all reuse it.

## Lists and order

1. Methods that accept a callback iterate over the elements that were present when iteration began, as does `for`. If the callback or loop body pushes new elements onto the list or table, those new elements are not visited during the current iteration. Each element is read when the loop reaches it, meaning in-place replacements are visible. No method shortens a list; if a list were ever shortened during iteration, the loop would stop early.
2. `Table(rows)` creates the columns named by the element type of `rows` and no others, ordered as in the first row. When the element type is a type parameter, the first row determines the columns.
3. Non-numeric values such as `NaN` sort after all numbers in ascending order and first under `desc`. `min`, `max`, `min_by`, and `max_by` always return a non-numeric value if one appears, ensuring invalid numbers are never silently dropped.
4. `xs.zip(ys)` and `m.items()` yield pairs for use in `for (x, y) in ...`. `zip` raises an error if the two lists have different lengths. `xs.enumerate()` yields `{at, value}` records, matching streams.
5. `mean` and `sd` accept lists, columns, and distributions. On observed data, `sd` divides by n - 1, and both functions match `stats` to the last bit.
6. `d.map(f)` calls `f` on every sample of a distribution while keeping each output paired with `d`. Samples ruled out by conditioning are never passed to `f`, allowing expressions like `(d | d > 0).map(math.log)` to succeed.
7. Map keys, set elements, group keys, and `sort(by:)` keys must be ordered types or `bool` (with `false` ordered before `true`). `<`, `min_by`, and plain `sort` reject `bool`.
8. `a to b`, `uniform`, and `gauss` reject non-finite endpoints, centres, or spreads on the line that constructs the distribution.

## Derives

Placing `@derive(Name, ...)` above a type or service generates Monty source code that is checked like ordinary code. `monty expand file.mt` prints the generated source. Generated functions live under the namespace of the declaration that they derive from.

| Derive | On | Gives |
|---|---|---|
| `Row` | type | `T.create(db)`, `insert`, `insert_all`, `all`, `find`, `where` over sqlite |
| `Csv` | type | `T.read_csv(path)`, `T.write_csv(path, rows)` |
| `Args` | type | `T.parse(args)`, with `--help` from the doc comments |
| `Gen` | type | `T.gen() -> Dist[T]`, respecting `where` constraints |
| `Http` | service | `S.serve(port)`, `S.handle(request)`, `S.client(url)`, `S.openapi()` |
| `Cli` | service | `S.cli(args)`, one subcommand per operation |

`Http` reads `@get("/users/{id}")`, `@post`, `@put`, and `@delete` attributes on operations. Path parameters fill the matching named argument, a record argument maps to the JSON body, and remaining arguments become query parameters. Input types validate every part of the request, returning HTTP 400 with a list of every validation error if the input does not match. `S.client(url)` returns a layer, making a remote service indistinguishable from a local one to its callers.

`monty_derive::parse` is how both the loader and the CLI read a file. It inserts each derive's generated code into the syntax tree as a `StmtKind::Module` immediately after the declaration. The generated module's body can see the file's own types, services, and layers, its public names are accessed through the declaration's name, and any error inside it is reported on the `@derive` line. On a service, a declared operation takes precedence over a derived name.

A test can loop over a distribution: `test "round trips" for o in Order.gen()` runs 100 seeded samples and shrinks any failing case to the smallest counterexample it can find.

## Evidence in science

A sequencer's base call is an estimate with a stated error rate, which is exactly what `Dist` and `@` model. The `bio` package propagates quality scores through its operations. A genotype has type `Dist[Genotype]`, preventing a program from treating a variant as called without explicitly stating the required confidence threshold. A p-value is an ordinary number, and every statistical test in `stats` returns its effect size and confidence interval alongside the p-value.

`d.quantile(p)`, `d.median()`, and `d.interval(0.9)` (which returns `{low, high}`) inspect a `Dist[num]`. A known number is accepted wherever a distribution is expected with zero spread, and `gauss(1, 0)` equals the number `1`.

A record of distributions acts as a single joint distribution. `let p: Dist[P] = {a: gauss(0, 1), b: 1 to 2}` produces a `Dist[P]` where `p.a` is the original distribution and all fields remain paired by sample index (`Sampler::Joint`). Whether a `Dist[T]?` is `missing` is a plain boolean.

## Mechanisms

`solve`, `fit`, and `infer` call user functions thousands of times and require both values and derivatives. They obtain both by tracing the function on symbolic numbers.

`Host::trace` executes the function once on `Value::Sym`, a numeric type that records every operation performed on it. The result is a `Tape` of steps defined in `crates/monty-vm/src/trace.rs`. `crates/monty-std/src/kernel.rs` evaluates a tape over plain numbers, over dual numbers for forward-mode derivatives, and in reverse mode for the gradient of a scalar output. Because a tape holds no VM values, threads can share it safely.

1. Each comparison inside the traced function records a guard on the tape. If later inputs take a different branch and miss the guard, the function is traced again for the new path. A function that repeatedly hits new branches falls back to plain execution.
2. Any operation that a tape cannot replay ends tracing. This includes printing, random draws, sliders, service operations, and writes to external variables. The function then runs normally on every call, with derivatives approximated by central differences.
3. Errors raised during tracing are suppressed; the subsequent plain call reports the error on its own line.
4. Calls to `solve.ode`, `solve.root`, and `solve.integral` inside a traced function are recorded as a single block on the outer tape with a nested tape of their own.
5. Native functions participate in tracing through `Host::each`, which also handles columns, distributions, and plain numbers. `Host::each_by` supplies the derivative rule; a native function without one cannot be traced.

The families in `crates/monty-std/src/families.rs` each define sampling, log density, and the derivatives of log density. `gauss`, `uniform`, and `a to b` live in the same module. Priors and likelihoods require a value with a known distribution family, which arbitrary arithmetic on a `Dist` destroys.

- `fit` starts optimisation from several initial points and keeps the best solution. Confidence intervals come from profile likelihoods. If a parameter's profile likelihood never rises, that parameter is unidentifiable and `params` is `missing`.
- `infer` runs the No-U-Turn Sampler with Stan's warm-up schedule, using one thread per chain. When a chain encounters a branch that no existing tape covers, it asks the main thread to trace the new branch. Each chain has its own random generator seeded from `Host::random`, keeping results independent of thread scheduling. `params` is `missing` when R-hat exceeds 1.05, when the effective sample size per chain falls below 25, or when more than 1% of draws diverge.
- `cause` uses the adjustment criterion to identify every valid adjustment set. Standard errors are computed from each row's influence function.

Native types cannot be generic, so a generic result is returned as a record whose native object lives in a field starting with `_`. Nothing in the checker connects the units of a state vector to the units of its derivatives, meaning `solve.ode` compares only their field names.

## Numbers

A number is an `f64`. Whole numbers are represented exactly up to 2^53, which covers any genomic position. Numeric literals may include exponents (`1e-6`) and underscores (`3_200_000_000`).

`^` is bitwise exclusive OR. Using it beside a numeric literal is a check error because authors who write `x ^ 2` almost always mean `x ** 2`. Using `^` between two variables is still permitted.

### Units

`num[m/s^2]` is a number with a unit. `*` and `/` combine units, while `+`, `-`, `%`, and comparisons require matching units on both sides. A numeric literal inherits its unit from a type annotation, `0` matches any unit, and `as` adds or removes a unit. Estimates carry units as well: `let far: Dist[num[m]] = 20 to 40`. Writing `x > 9.7` when `x` has a unit is rejected for the same reason as passing an unannotated argument: the expected unit is invisible on that line, which is how degrees get confused with radians. `docs/robotics.md` on the `soa-tables` branch documents the complete rules, and `tests/units.mt` there is the shared test suite.

Units exist only in the checker. Every type stored in `Checked` has its units erased to `num`, keeping a single numeric type in the compiler. Hover tooltips and diagnostic messages preserve units.

Error messages refer to a record by the generic type that it instantiates, such as `Grey[num[um]]`. A package function whose first parameter is a specific instantiation, such as `Grey[num]`, is a method on that instantiation only.

A type parameter bounded by `[F: lit]` preserves a string argument as its literal type. Package generic types are applied as `robot.Pose["base", "tool"]`. `json as Map[str, T]` converts a JSON object into a typed map. An `as` expression inside a package resolves its target types within that package's scope.

## In a browser

`just site-wasm` builds `monty-wasm` for `wasm32-unknown-unknown`. The module is 7.8 MB, and 1.7 MB when compressed with Brotli. It exports plain functions without generated bindings, and `www/src/lib/machine.mjs` is the only JavaScript code that runs it. The playground executes the module inside a web worker and terminates the worker to stop a running program.

`monty-vm` and `monty-std` enable a `native` feature by default for capabilities that browsers do not support. Without that feature, `host.rs` is replaced by `browser.rs`, which exposes the same interface. Packages read and write files through `monty_vm::disk`, which wraps `std::fs` on native targets and an in-memory map in the browser.

| Service | In a browser |
|---|---|
| `Fs` | Held in memory for as long as the page. Saving an image is refused. |
| `Clock`, `Random` | The page's own |
| `Net`, `Model`, `Proc` | Refused with a message that names the service, unless the program provides a layer |

SQLite, `foreign` blocks, and LeRobot datasets are also unavailable in the browser. Every `Wire` and `Socket` method that a package calls requires a matching method in `browser.rs`, and `just site-wasm` fails if one is missing. Packages that use threads rely on `rayon`, which falls back to single-threaded execution on WebAssembly.

## The website

`www/` pulls its language reference directly from the binary. `just site-data` writes `www/src/data` from `monty doc --json`, and `monty doc --json builtins` lists the names that require no import. `monty hints` prints JSON metadata for every name in a program, supplying the data behind hover tooltips.

`just editor-words` generates the word lists in `editors/` from the lexer and the checker, and a test fails if they fall out of sync. Another test runs every program in `docs/guide` and compares its output with the website. `just site-test` runs those same programs on the WebAssembly module that the browser uses.

## Agents

`monty mentat`, `monty ask`, and `monty diff` answer static questions about a program, and `monty mcp` exposes them to an agent alongside tools that run code. [`mentat.md`](mentat.md) specifies the protocol. This repository uses version 2 because a function's `needs` clause is now part of its interface.

`Loader::within` checks untrusted source code. It refuses to load any module outside the specified root directory, except for installed packages.

## Working rules

- `tests/golden` defines the behaviour that users rely on. Change a golden file only intentionally, and review its diff carefully.
- Never call `unwrap` on anything that a user program or file could trigger. Users must see a Monty error with a line number, never a panic.
- Comments explain why the code is shaped the way it is. They never describe a change or a plan.
- Every algorithm in `stats`, `bio`, `imaging`, `solve`, `fit`, `infer`, and `cause` is tested against a published table or a reference implementation named in the test.
