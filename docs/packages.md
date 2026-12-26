# Packages

> Design note. Implemented.

> A package is a directory, reached through a namespace, and located
> relative to the code that asks for it.

`DESIGN.md`, "The language-versus-library test", ends: *"The language
should define the algebra. Libraries should supply the vocabulary and
implementations."* Monty had no libraries. Every `.mt` file was checked
in isolation and nothing could refer to anything in another file. This
note adds the smallest thing that makes a library possible.

```monty
use "packages/sqlite"
use "vendor/analytics" as stats

let db = sqlite.open("shop.db")

fn rows(d: sqlite.Db) -> num {
  return len(stats.summarise(d))
}
```

## What a package is

A package is a **directory**, and every `.mt` file directly inside it is
part of the same module, loaded in name order. A single file is also a
module, so `use "helpers"` finds `helpers.mt`. This is Go's shape: the
directory is the unit, the import is a path, and there is no manifest,
no `mod` declaration and nothing to configure. Rust's crates, features
and `pub(crate)` are more machinery than a language this size earns.

Everything declared at a module's top level is exported except names
beginning with `_`. Go decides this by capitalisation, which monty
cannot copy because capitalisation already separates types from values.

## Namespaces

A module is always reached through a namespace, which defaults to the
last path segment and can be renamed with `as`. There is no unqualified
import, because a driver exports `open`, `query` and `close`, and those
belong to something.

The namespace **is a record**. That is the whole implementation: `A.Attr`
on a record already resolves a field's type and emits a hover, `A.Call`
on an attribute already dispatches, and the formatter and language server
already handle both. A module's types are the one thing a record cannot
carry, so they travel as dotted names — `sqlite.Db` parses to the single
name `"sqlite.Db"`, which every later stage handles unchanged.

Two things a namespace is not: it cannot be assigned into, and it is not
a value you can build. `Module` is its own runtime kind for exactly that
reason, and it prints as `<module sqlite>`.

## Resolution

A spec beginning with `./` or `../` is a **path**, resolved relative to
the importing file rather than the working directory. Code is located
relative to code. This differs deliberately from `json("orders.json")`,
which resolves against the working directory, because data is an input
to a program and a module is part of it.

Anything else is a **package**, and is looked for on a search path:

1. every directory in `MONTY_PATH`, so a checkout can shadow an install;
2. any `monty_packages` directory beside the importing file or above it,
   which is how a project vendors a dependency;
3. `~/.monty/monty_packages`, which is where a package is installed for
   the user.

The distinction is the one Node and Deno draw and Python draws with a
leading dot, and it exists because `use "sqlite"` must be able to mean
"the sqlite package", not "a directory that happens to sit here". Go
goes further and forbids relative imports entirely; monty keeps them
because a program built from a few files beside each other should not
have to install anything.

Because a package is only a directory, installing one is putting it
where monty looks:

```sh
git clone https://github.com/hill/monty-sqlite ~/.monty/monty_packages/sqlite
```

There is no manifest and no registry. That is the Go position — the
import names the thing, and fetching is a separate concern — and it is
where monty stops for now. A lockfile pinning a revision per package is
the obvious next step, and would be the first configuration file the
language has ever needed, so it should wait until something actually
breaks without it.

A module is checked once and executed once per program, keyed by its
resolved path. A cycle is an error naming the whole loop —
`import cycle: a.mt -> b.mt -> a.mt` — reported unwrapped rather than
nested inside one "does not check" message per level.

## Checking and loading are separate

This is the load-bearing decision. `monty lint` and the language server
run **no user code**, and the language server re-checks on every
keystroke. So the loader has two halves:

- `check(path)` parses and type-checks a module. It runs nothing.
  `lint`, `fmt` and the LSP use it.
- `load(path)` calls `check`, then executes the module's top level once.
  `run` and `test` use it.

Keeping these apart is what will let a package ship native code without
the checker ever importing it: a package declares its types in monty and
supplies implementations beside it, so `check` reads declarations while
only `load` imports anything.

## Rules

1. A module SHOULD be reached through a namespace. Unqualified import
   would need a merge policy into a flat, persistent, rolled-back module
   scope, and would make `open` mean whichever package was imported last.
2. Checking a module SHOULD run no user code. Anything that breaks this
   makes linting unsafe.
3. A module's top level SHOULD run once, and SHOULD have no side effects
   worth noticing. It runs at import, as Python's does.
4. A name beginning with `_` SHOULD stay inside its module.
5. A path SHOULD resolve against the importing file.
6. A cycle SHOULD be an error, not a partially-initialised module. Monty
   is too small to need the partial-definition machinery that would make
   cycles work.

## Native extensions

> This section describes the first implementation, in Python, which is in git at
> `f48cbb3`. Today only the packages inside the binary have a native half, and it
> is Rust in `crates/monty-std`. A package of your own reaches a C library through
> `foreign`, and a sibling `.py` is not read.

A package directory may also contain a sibling `.py`. The `.mt` file
declares the types; the `.py` supplies the implementations:

```monty
native type Db
native fn open(path: str) -> Db
```

The declaration is the source of truth for everything the checker needs,
so `lint` and the language server never import the Python. Only `run`
and `test` load it, and loading verifies that the module satisfies every
declaration. This is the shape of a C header, Zig's `extern fn` and a
Python `.pyi` stub — and it is what makes rule 2 survive contact with
native code.

Neither Go nor Rust is the model here. Go's cgo and its `plugin` package
are both awkward and little used; Rust compiles native crates into the
binary. Monty is written in Python, so a package's native half is an
ordinary Python module and `import` does the work.

A native half should bind the library it is a driver for, not another
language's driver for it. `packages/sqlite/native.py` calls libsqlite3
through `ctypes` — `sqlite3_open_v2`, `prepare_v2`, `step`, `column_*`,
`bind_*` — which is the same layer CPython's `_sqlite3` extension
occupies. It does not use Python's `sqlite3` module at all. Three things
follow from owning that layer:

- **Integer precision is exact.** The check that refuses a SQLite
  INTEGER above 2^53 happens where the int64 is still intact. A driver
  built on Python's `sqlite3` would only see a Python int and would have
  to guess at the boundary.
- **Transactions are explicit.** `begin`, `commit` and `rollback` are
  issued directly, with none of the implicit-transaction behaviour a
  DB-API driver layers on. The first draft of this package fought
  exactly that behaviour.
- **A cursor really streams.** `rows()` steps one row per pull and
  finalises the statement when the stream drains, so a large table is
  never materialised.

Loading verifies the two halves agree: a `native fn` with no Python
behind it is an error naming the file and the missing name, so a
declaration is never a lie. A native function may take the interpreter
as its first argument, by setting `wants_interpreter` on it, which is
how `sqlite.transaction(db, fn() { ... })` runs a monty closure and
rolls back if it fails. With no `try` in the language, a callback is the
only place a rollback can live.

`use` of a package with a sibling `.py` executes arbitrary Python when
the program runs. That is the same trust you extend to any dependency,
and it is stated here rather than hidden.

## What building one found

[`monty-sqlite`](https://github.com/hill/monty-sqlite) is the first
package, and deliberately lives in its own repository: a package that
only works when it sits inside the language's own tree is not a package.
Writing it turned up five things worth recording.

1. **Rows leave as `Json` and convert at the call site.** The driver
   never hears about `Order`. `sqlite.all(db, sql) as Order[]` applies
   `where` constraints, fills defaults and turns SQL NULL into `missing`
   using machinery that already existed. This is not a workaround; it is
   the design working.
2. **Parameters bind through a record.** Monty lists are homogeneous, so
   a positional `?` list of mixed types is inexpressible. Records are
   the only heterogeneous container, so named binding is the only option
   — and it is the safer one anyway.
3. **A generic parameter is how a native takes "any record".** Records
   are invariant, so `params: {}` would reject `{id: 1}`. Declaring
   `native fn query[P](db: Db, sql: str, params: P) -> Json` accepts any
   shape, which is the workaround for the missing width subtyping.
4. **Keywords had to become legal field names.** `pragma table_info`
   returns a column called `type`, which was a reserved word. A field
   name cannot be anything else where it appears, so keywords are now
   allowed after `{`, `,` and `.`.
5. **The native half should be as thin as the language allows.** The
   first draft had `tables`, `columns` and `insert` in Python for no
   reason: they only build SQL. Moving them to monty needed two small
   builtins, `fields(record)` and `list.join(sep)`, plus `str.lower()`.
   What is left is what genuinely touches the connection or the batch
   API — ten declarations, and everything else is ordinary monty.

## Sources

- Pike et al., [The Go Programming Language Specification: Packages](https://go.dev/ref/spec#Packages),
  and [Organizing a Go module](https://go.dev/doc/modules/layout). The
  directory as the unit, the import path, and the default namespace.
- The Rust Programming Language,
  [Managing Growing Projects with Packages, Crates, and Modules](https://doc.rust-lang.org/book/ch07-00-managing-growing-projects-with-packages-crates-and-modules.html).
  `use` and explicit aliasing, which monty takes; the crate machinery,
  which it does not.
- Python, [The import system](https://docs.python.org/3/reference/import.html).
  Module objects as namespaces, execution on first import, and native
  modules indistinguishable from pure ones at the call site.
- Zig, [extern](https://ziglang.org/documentation/master/#extern) and C
  header files. Declaring a foreign signature so the compiler needs no
  foreign code.
- Kernighan and Ritchie, *The C Programming Language* (2nd edition,
  1988), on separating declaration from definition — the oldest version
  of the idea that keeps monty's linter side-effect free.

## Foreign functions

A package binds a C library by declaring it, not by shipping code in
whatever language monty is implemented in:

```monty
foreign "sqlite3" {
  fn sqlite3_open_v2(cstr, out, i32, ptr) -> i32
  fn sqlite3_column_text(ptr, i32) -> cstr
}
```

The C types are spelling for the marshalling only. A `foreign fn`'s
monty-facing signature is ordinary monty: `i32`, `i64` and `f64` are a
`num` each way, `cstr` is a `str` going in and a `str?` coming back
(because a C string may be null), `ptr` is an opaque address, and `out`
is a `cell` the callee writes through. `cell()`, `cell_ptr`, `cell_str`,
`null`, `is_null` and `ptr_of` are the whole supporting vocabulary.

Parameters may be named, and a name at the call site means what it says:

```monty
foreign "sqlite3" {
  fn sqlite3_bind_text(stmt: ptr, index: i32, text: cstr, bytes: i32, free: ptr) -> i32
}
```

A `struct` declaration is a C struct passed and returned **by value**,
which monty sees as an ordinary record. Its name becomes a type, so it
can be written in annotations:

```monty
foreign "./libdemo.so" {
  struct Point { x: f64, y: f64 }
  fn distance(a: Point, b: Point) -> f64
  fn midpoint(a: Point, b: Point) -> Point
}

let mid = midpoint({x: 0, y: 0}, {x: 3, y: 5})   # {x: 1.5, y: 2.5}
```

Only `#[repr(C)]` layout is meant here. `repr(Rust)` is deliberately
unspecified, which is why a Rust library that wants callers marks its
structs.

## Callbacks

A parameter written as a function type is a C function pointer, and monty
functions can be passed as one:

```monty
foreign "./libdemo.so" {
  fn count_where(wanted: fn(i32) -> i32, from: i32, to: i32) -> i32
}

count_where(fn(n: num) -> num {
  if n % 2 == 0 {
    return 1
  }
  return 0
}, 0, 20)
```

Two hazards make callbacks worth designing rather than casting, and both
are handled at the boundary rather than left to the caller.

**A failing callback cannot unwind through C.** Throwing across a foreign
stack frame is undefined behaviour, and the usual alternative is worse:
most bindings print the error and hand C a zero, so the program carries
on with wrong data. Monty catches the failure, gives C a defined value,
and raises it again the moment the foreign call returns:

```text
error (line 5): the callback gave up (raised inside a callback given to montydemo_repeat)
```

Loud, at the call site, and never undefined. Nothing leaks into the next
call.

**A library may keep the pointer.** `atexit`, a signal handler and a
progress callback all outlive the call that registered them, so a
trampoline is kept alive as long as the function it wraps, and one
closure passed repeatedly reuses one trampoline rather than making a new
one each time.

Two restrictions fall out of ownership, and both are refused at check
time rather than at run time. A callback cannot return `cstr`, because
the bytes would have to outlive the call and neither side owns them; and
a callback cannot itself take a callback, because there is nothing
sensible to keep alive. Pass a pointer and unpack it on the other side.

The signature is checked before anything loads: passing
`fn(s: str) -> str` where `fn(i32) -> i32` is declared is a type error,
not a stack corruption.

Only `run` and `test` load a library; `check` reads the declaration, so
linting a project still runs nothing. Rust changes nothing here: a Rust
library exposes a C ABI through `extern "C"`, so one C-ABI foreign block
reaches both.

This replaces the earlier `native` declarations backed by a sibling
Python file. That design worked, but it hard-coded monty's current
implementation language into every package: reimplement monty in Rust and
every package breaks. A `foreign` block does not care.

## What writing a driver in monty cost

`monty-sqlite` is now monty calling libsqlite3 directly, with no Python
in the package at all. Getting there needed eight additions, each
individually defensible and worth listing together, because together they
change the language's character:

| Addition | Why the driver could not be written without it |
|---|---|
| `foreign` blocks, `ptr`, `cell`, `out` | calling C at all |
| `while` | stepping a cursor is "loop until done"; `for` over a list cannot express it |
| `fail(message)` | a library has to be able to say why it stopped |
| `json_of(value)` | monty could read untyped data but not produce it |
| `json_object(names, values)` | a row's column names are known only at run time, and a record's fields are part of its type |
| `Json.names`, `Json.at` | a driver must read data whose shape it discovers, which the one-door rule deliberately withheld |
| `fields(record)`, `list.join`, `str.lower/upper/trim` | building SQL from a record |
| `missing` as a polymorphic optional | `let found = missing` then assigning to it, which `docs/errors.md` had already specified |

Two of those weaken a stated principle. `names` and `at` open
the `Json` black box that `docs/schemas.md` closed on purpose: `as` is
the door for data whose shape a program knows, and these are for data
whose shape it must discover. A driver is explicitly in the second
business, but the exception should stay rare.

Two bugs in monty surfaced only because a real library exercised it.
Strings had no `\u` escape and silently dropped the backslash on any
unknown one, so `日` became the letter `u` — now `\u`, `\x`, `\r` and
`\0` are understood and an unknown escape is an error. And `len` counts
characters while C counts bytes, which truncated every non-ASCII string
until the driver passed `-1` for "NUL-terminated" instead.

## The packages that ship

`sys` and `web` ship beside the interpreter and are ordinary monty
packages, so `use "sys"` resolves with nothing installed and the source
reads as an example of the language rather than a black box.

Putting them in packages rather than in the interpreter is the point: if
a shipped package needs a language feature that other packages do not
have, that is a bug in the package system, not a reason for a private
door.
