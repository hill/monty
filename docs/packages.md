# Packages

> Design note. Implemented.

> A package is a directory, reached through a namespace, and located
> relative to the code that asks for it.

`DESIGN.md`, "The language-versus-library test", ends with: *"The language should define the algebra. Libraries should supply the vocabulary and implementations."* Originally, Monty had no libraries: every `.mt` file was checked in isolation and could not refer to anything in another file. This note adds the smallest mechanism needed to support libraries.

```monty
use "packages/sqlite"
use "vendor/analytics" as stats

let db = sqlite.open("shop.db")

fn rows(d: sqlite.Db) -> num {
  return len(stats.summarise(d))
}
```

## What a package is

A package is a **directory**. Every `.mt` file directly inside it belongs to the same module and is loaded in alphabetical order. A single file also counts as a module, meaning `use "helpers"` resolves to `helpers.mt`. This design follows Go: the directory is the unit, the import specifies a path, and there is no manifest, no `mod` declaration, and no extra configuration. Rust's crates, feature flags, and `pub(crate)` visibility add more machinery than a language of this size needs.

Every top-level declaration in a module is exported except names that begin with `_`. Go controls visibility through capitalisation, which Monty cannot adopt because capitalisation already distinguishes types from values.

## Namespaces

A module is always accessed through a namespace. By default, the namespace is the last segment of the import path, and you can rename it with `as`. Monty forbids unqualified imports because drivers export common names like `open`, `query`, and `close` that should remain scoped to their module.

Internally, a namespace **is a record**. That reuses existing compiler machinery: `A.Attr` on a record already resolves field types and emits hover tooltips, `A.Call` on an attribute already dispatches calls, and the formatter and language server already handle both. Module types are the only item that a record cannot store, so they travel as dotted names: `sqlite.Db` parses to the single identifier `"sqlite.Db"`, which every later stage handles unchanged.

Two restrictions distinguish a namespace from an ordinary record: you cannot assign into it, and you cannot construct one manually. For those reasons, `Module` is its own runtime kind and prints as `<module sqlite>`.

## Resolution

A specifier starting with `./` or `../` is a **path** resolved relative to the importing file rather than the working directory. Code is always located relative to code. This differs intentionally from `json("orders.json")`, which resolves against the working directory, because data files are runtime inputs while modules are part of the program.

Any other specifier is a **package**, resolved along this search path:

1. every directory in `MONTY_PATH`, letting a local checkout shadow an installed package;
2. any `monty_packages` directory beside the importing file or above it, letting a project vendor its dependencies;
3. `~/.monty/monty_packages`, where packages are installed for the user.

Node and Deno draw this same distinction, and Python draws it with a leading dot. It ensures that `use "sqlite"` always means "the sqlite package" rather than "a directory that happens to sit beside this file". Go forbids relative imports altogether; Monty keeps them because a small multi-file program should not require installation just to import a sibling file.

Because a package is simply a directory, installing one means placing it where Monty searches:

```sh
git clone https://github.com/hill/monty-sqlite ~/.monty/monty_packages/sqlite
```

There is no manifest and no registry. Following Go, the import names the package while fetching it remains a separate concern. A lockfile pinning a revision per package would be the first configuration file Monty has ever required, and can wait until a concrete problem demands it.

Each module is checked once and executed once per program, keyed by its resolved path. An import cycle is reported as an error that lists the full loop—`import cycle: a.mt -> b.mt -> a.mt`—rather than wrapping it inside nested "does not check" messages at each level.

## Checking and loading are separate

Separating checking from loading is a load-bearing design decision. Both `monty lint` and the language server execute **no user code**, and the language server re-checks files on every keystroke. The loader therefore has two distinct halves:

- `check(path)` parses and type-checks a module without executing anything. `lint`, `fmt`, and the LSP use it.
- `load(path)` calls `check` and then executes the module's top-level code once. `run` and `test` use it.

This separation also allows a package to ship native code without the checker ever importing that native code. A package declares its types and signatures in Monty while placing the implementations alongside them: `check` reads only the declarations, and `load` imports the implementation.

## Rules

1. A module SHOULD be reached through a namespace. Unqualified imports would require merging names into a flat, persistent, rolled-back module scope, making `open` refer to whichever package was imported last.
2. Checking a module SHOULD execute no user code. Breaking this rule would make linting unsafe.
3. A module's top level SHOULD execute once and avoid noticeable side effects. Like Python, top-level code executes at import time.
4. A name beginning with `_` SHOULD remain private to its module.
5. A relative path SHOULD resolve against the importing file.
6. An import cycle SHOULD be an error rather than a partially initialised module. Monty is too small to justify the partial-definition machinery needed to make cycles work.

## Native extensions

> This section describes the first implementation, in Python, which is in git at
> `f48cbb3`. Today only the packages inside the binary have a native half, and it
> is Rust in `crates/monty-std`. A package of your own reaches a C library through
> `foreign`, and a sibling `.py` is not read.

A package directory may also contain a sibling `.py` file. The `.mt` file declares the types, while the `.py` file supplies the implementations:

```monty
native type Db
native fn open(path: str) -> Db
```

Because the `.mt` declaration is the source of truth for everything that the checker requires, `lint` and the language server never import the Python module. Only `run` and `test` load it, verifying that the Python module satisfies every declaration. This mirrors C headers, Zig's `extern fn`, and Python `.pyi` stubs, and preserves rule 2 when packages include native code.

Neither Go nor Rust served as the model here. Go's cgo and its `plugin` package are awkward and rarely used, while Rust compiles native crates directly into the binary. Because this first version of Monty was written in Python, a package's native half was an ordinary Python module loaded with `import`.

A native half should bind the target library directly rather than wrapping another language's driver for it. `packages/sqlite/native.py` calls `libsqlite3` through `ctypes`—using `sqlite3_open_v2`, `prepare_v2`, `step`, `column_*`, and `bind_*`—which is the same layer that CPython's `_sqlite3` extension occupies. It does not use Python's `sqlite3` module at all. Owning that layer brings three benefits:

- **Integer precision is exact.** The check that rejects a SQLite `INTEGER` above 2^53 runs while the `int64` is still intact. A driver built on Python's `sqlite3` would see only a Python `int` and would have to guess at the boundary.
- **Transactions are explicit.** The driver issues `begin`, `commit`, and `rollback` directly, avoiding the implicit-transaction behaviour layered on by DB-API drivers. The first draft of this package fought exactly that behaviour.
- **A cursor truly streams.** `rows()` steps one row per pull and finalises the statement when the stream drains, avoiding materialising large tables in memory.

Loading verifies that both halves agree: a `native fn` without a matching Python implementation raises an error naming the file and the missing function, ensuring declarations never drift from implementations. A native function can request the interpreter as its first argument by setting `wants_interpreter` on it. That is how `sqlite.transaction(db, fn() { ... })` executes a Monty closure and rolls back if it fails. With no `try` in the language, a callback is the only place where rollback logic can live.

Importing a package with a sibling `.py` file executes arbitrary Python when the program runs. That carries the same trust model as any other dependency, and this document states it explicitly rather than hiding it.

## What building one found

[`monty-sqlite`](https://github.com/hill/monty-sqlite) was the first package and deliberately lives in its own repository, because a package that works only inside the language's own source tree is not really a package. Building it revealed five practical lessons:

1. **Rows leave as `Json` and convert at the call site.** The driver never needs to know about `Order`. Writing `sqlite.all(db, sql) as Order[]` applies `where` constraints, fills defaults, and turns SQL `NULL` into `missing` using existing machinery. Rather than being a workaround, this is the intended design.
2. **Parameters bind through a record.** Because Monty lists are homogeneous, a positional `?` list of mixed types cannot be expressed. Records are the only heterogeneous container, leaving named binding as the only option—and the safer one as well.
3. **A generic parameter lets a native function accept "any record".** Because records are invariant, `params: {}` would reject `{id: 1}`. Declaring `native fn query[P](db: Db, sql: str, params: P) -> Json` accepts any record shape, working around the lack of width subtyping.
4. **Keywords had to become legal field names.** `pragma table_info` returns a column named `type`, which was previously a reserved word. Because a field name cannot be anything else in its syntactic position, keywords are now permitted after `{`, `,`, and `.`.
5. **The native half should be as thin as the language allows.** The first draft implemented `tables`, `columns`, and `insert` in Python unnecessarily, since they only build SQL strings. Moving them into Monty required two small builtins (`fields(record)` and `list.join(sep)`) plus `str.lower()`. What remains is only what directly touches the connection or the batch API: ten declarations, with everything else written in ordinary Monty.

## Sources

- Pike et al., [The Go Programming Language Specification: Packages](https://go.dev/ref/spec#Packages),
  and [Organizing a Go module](https://go.dev/doc/modules/layout). The
  directory as the unit, the import path, and the default namespace.
- The Rust Programming Language,
  [Managing Growing Projects with Packages, Crates, and Modules](https://doc.rust-lang.org/book/ch07-00-managing-growing-projects-packages-crates-and-modules.html).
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

A package binds a C library through a `foreign` declaration rather than shipping code written in Monty's implementation language:

```monty
foreign "sqlite3" {
  fn sqlite3_open_v2(cstr, out, i32, ptr) -> i32
  fn sqlite3_column_text(ptr, i32) -> cstr
}
```

The C types specify marshalling only. Every `foreign fn` presents an ordinary Monty signature: `i32`, `i64`, and `f64` convert to and from `num`, `cstr` is `str` on input and `str?` on output (because a C string may be null), `ptr` is an opaque address, and `out` is a `cell` that the callee writes through. The supporting vocabulary consists of `cell()`, `cell_ptr`, `cell_str`, `null`, `is_null`, and `ptr_of`.

Parameters may be named, and callers can pass arguments by those names:

```monty
foreign "sqlite3" {
  fn sqlite3_bind_text(stmt: ptr, index: i32, text: cstr, bytes: i32, free: ptr) -> i32
}
```

A `struct` declaration represents a C struct passed and returned **by value**, exposed to Monty as an ordinary record. Its name becomes a type that you can use in annotations:

```monty
foreign "./libdemo.so" {
  struct Point { x: f64, y: f64 }
  fn distance(a: Point, b: Point) -> f64
  fn midpoint(a: Point, b: Point) -> Point
}

let mid = midpoint({x: 0, y: 0}, {x: 3, y: 5})   # {x: 1.5, y: 2.5}
```

This applies strictly to `#[repr(C)]` layout. Because `repr(Rust)` is intentionally unspecified, Rust libraries meant to be called from Monty must mark their structs explicitly.

## Callbacks

A parameter declared with a function type maps to a C function pointer, letting you pass Monty functions directly as C callbacks:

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

Two hazards make callbacks worth designing carefully at the boundary rather than leaving to raw pointer casts.

**A failing callback cannot unwind through C.** Throwing an exception across a foreign stack frame is undefined behaviour, and the usual workaround is even worse: printing the error and returning zero to C lets the program continue with corrupted data. Monty instead catches the failure, returns a defined placeholder value to C, and re-raises the error the instant the foreign call returns:

```text
error (line 5): the callback gave up (raised inside a callback given to montydemo_repeat)
```

The failure is reported loudly at the call site, never triggers undefined behaviour, and never leaks into subsequent calls.

**A library may retain the function pointer.** `atexit`, signal handlers, and progress callbacks all outlive the call that registered them. Monty keeps each trampoline alive for as long as the function that it wraps, and reuses the same trampoline whenever a closure is passed repeatedly instead of allocating a new one each time.

Two ownership restrictions are enforced at check time rather than at runtime. First, a callback cannot return `cstr` because the bytes would have to outlive the call with no clear owner on either side. Second, a callback cannot itself accept another callback because there is no sensible lifetime rule for keeping nested trampolines alive. Pass an opaque pointer and unpack it on the other side instead.

Callback signatures are verified before any library loads: passing `fn(s: str) -> str` where `fn(i32) -> i32` is declared produces a type error rather than stack corruption.

Only `run` and `test` load dynamic libraries; `check` reads only declarations, keeping linting side-effect free. Moving the runtime to Rust does not break this design: Rust libraries expose a C ABI through `extern "C"`, and one C-ABI `foreign` block works with either implementation.

`foreign` blocks supersede the earlier `native` declarations backed by sibling Python files. That earlier design worked, yet it tied every package to Monty's implementation language—rewriting Monty in Rust would have broken every package. A `foreign` block has no such dependency.

## What writing a driver in monty cost

`monty-sqlite` now calls `libsqlite3` directly from Monty without any Python in the package. Getting there required eight language additions, each individually defensible and worth listing together because they collectively shaped the language:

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

Two of those additions weaken earlier design principles. `names` and `at` open the `Json` black box that `docs/schemas.md` intentionally closed: `as` handles data whose shape a program knows in advance, while `names` and `at` handle data whose shape must be discovered at runtime. Drivers genuinely fall into the second category, though the exception should remain rare.

Two bugs in Monty surfaced only when a real library exercised it. Strings previously lacked a `\u` escape and silently dropped the backslash on unknown escapes (turning `日` into the letter `u`). Now `\u`, `\x`, `\r`, and `\0` are recognised, and unknown escapes raise an error. In addition, `len` counts characters whereas C counts bytes, which truncated non-ASCII strings until the driver switched to passing `-1` for "NUL-terminated".

## The packages that ship

`sys` and `web` ship alongside the interpreter as ordinary Monty packages. `use "sys"` resolves without installing anything, and their source code serves as readable examples rather than opaque native code.

Implementing them as regular packages is intentional: if a shipped package requires a language feature that third-party packages lack, that is a bug in the package system rather than a justification for a private backdoor.
