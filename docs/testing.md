# Tests

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented.

> A test belongs beside the code it checks, and a table of cases is a
> loop, not a decorator.

`docs/notebook.md` already assumed that "small expected values used as
regression tests" would be "ordinary Monty assertions". There were none.
This note adds them, and the block that holds them.

```monty
## How much is owed, including discount.
fn owed(o: Order) -> num { ... }

test "a line total multiplies quantity by unit price" {
  assert line_total({qty: 3, sku: "MT-100", unit: 4}) == 12
}

test "owed subtracts a discount" for {discount, want} in [
  {discount: 5, want: 15},
  {discount: 0, want: 20},
  {discount: 20, want: 0},
] {
  assert owed(one_line_order(discount)) == want
}

test "a row that breaks a constraint does not convert" {
  assert fails {
    json_text("[{\"total\": -1}]") as Order[]
  }
}
```

`monty test` runs every test block beneath the current directory.
`monty run` skips them. `monty lint` still checks them, so a test that
does not compile is an error before it is a failure.

## Why it is in the language

Against the `DESIGN.md` checklist, three of the six apply. The checker
must reason about a test block, because its body is type-checked but
exports nothing and its case variables are bound from a pattern. It
changes evaluation strategy, because `run` skips what `test` executes.
And tooling benefits: an editor lists tests as document symbols and can
offer to run one.

A library could not do it. `assert` as a function would receive an
evaluated `bool` and could not report the expression that produced it,
and no library can make `monty run` skip a call.

## Parameterized cases

The `for` clause is the ordinary loop clause. It reuses the same
`pattern()` parser, the same binding rules and the same runtime
destructuring as `for x in xs`, so record patterns, list patterns,
renaming and `...rest` all work with no new machinery.

Each case is a separate test, named by its own canonical presentation:

```text
owed subtracts a discount {discount: 20, want: 0}
```

Cases are records rather than tuples because monty lists are homogeneous
and most tables mix types. A table of one type may use a plain variable:
`test "is positive" for n in [1, 2, 3] { assert n > 0 }`.

## Assertions

`assert` is a statement, so a failure can show its own source. A failed
comparison prints both sides; a failed `and` reports the conjunct that
was false; a failed `not` prints the value.

```text
error (line 14): assert add(a, b) == want
  left:  0
  right: 1
```

The condition goes through the same rule as `if`, so
`assert gauss(1, 1) > 0` is refused with the familiar "branching on a
distribution without a confidence level" and its `@` fix-it. Assertions
are legal outside a test too, where they are an ordinary failure.

`assert fails { ... }` passes when the block raises. Monty has no `try`,
so this is the only way to test an error path, and error paths are most
of what a marshalling or driver test wants to cover.

`a near b` is approximate equality for numbers and durations, because
a num is a float and `0.1 + 0.2 == 0.3` is false while both sides print
as `0.3`. The default tolerance is one part in a million, relative to
the larger value, with a 1e-12 floor so comparisons against zero pass.
That default is right for arithmetic and wrong for sampled statistics,
where the deviation is statistical, so `assert mean(commute) near 30`
fails honestly and `assert mean(commute) near 30 within 2` is the
spelling. A failed `assert a near b` prints both sides, the same as a
comparison. Exact `==` stays right for counts, indexes and strings.
[`docs/near.md`](near.md) has the design, including why `"cat" near
"kitten"` is refused in favour of `"cat" ~ "kitten" > 0.8`.

## Setup

`before` and `after` blocks run around each test, in the test's own
scope, so what `before` declares the body can see:

```monty
before { let db = memory() }
after  { close(db) }
```

`after` runs even when the body failed, which is what makes it useful
for releasing a handle in a language with no `defer`. Both must appear
above the first test in the file, so that reading top to bottom tells
you what is in scope.

## Rules

1. A test SHOULD be skipped by `run` and checked by `lint`. A test that
   does not compile is a broken program, not a failing test.
2. A test SHOULD NOT export names. Its body gets a child scope of the
   module scope.
3. A test SHOULD NOT assign to a module-level name. `Env.set` walks
   parents, so an assignment would leak into later tests. Reading module
   state is fine and expected.
4. A test's seed SHOULD depend on its name and its file, and nothing
   else. `sha256(path + "\0" + display name)` is set before each body,
   so a distribution drawn in a test keeps its values when an unrelated
   test is edited. The notebook seeds from the whole-file revision
   (`monty/notebook.py:176-181`); tests deliberately do not, because a test
   that changes its answer when a neighbour changes is not a test.
5. One failure SHOULD NOT block the rest. Unlike a notebook, where a
   failed cell blocks its dependents, tests are independent by
   construction.
6. `test` and `assert` are reserved. `before`, `after` and `fails` are
   not: they are recognised only where nothing else can appear, because
   they are too useful as ordinary names to take.
7. On a terminal the runner draws one row per file and fills a green
   dot or a red cross the moment each test settles, with the failure
   details after the grid and the summary last. A file that cannot
   start at all reads "did not run", which separates a broken
   environment from a failing assertion. Pipes get plain text so
   captured output stays stable, `MONTY_COLOR=1` forces the colour
   path and `NO_COLOR` wins over everything.

## Limitations

A file with no test blocks is never executed — `monty test` parses first
and skips it — so running the tests does not run every program in the
tree. A file with tests does execute its top level once, before its
tests, which is how tests see module-level values.

In-place mutation of a shared list or record still leaks between tests.
Rule 3 covers rebinding, not mutation.

## Sources

- Beck, [Simple Smalltalk Testing: With Patterns](https://web.archive.org/web/20150315073817/http://www.xprogramming.com/testfram.htm)
  (1994). The xUnit pattern, and the argument for tests living with the
  code.
- Zig, [Zig Test](https://ziglang.org/documentation/master/#Zig-Test).
  `test "name" { ... }` as a top-level declaration, skipped unless the
  test runner asks for it. The syntax monty takes.
- The Rust Programming Language,
  [How to Write Tests](https://doc.rust-lang.org/book/ch11-01-writing-tests.html).
  Tests in the same file as the code, `#[cfg(test)]` to exclude them
  from an ordinary build, and `#[should_panic]`, the ancestor of
  `assert fails`.
- pytest,
  [Parametrizing tests](https://docs.pytest.org/en/stable/how-to/parametrize.html)
  and
  [Assertion introspection](https://docs.pytest.org/en/stable/how-to/assert.html).
  The case table, and showing the values behind a failed comparison.
- Go, [Testing](https://pkg.go.dev/testing) and the table-driven test
  idiom, which is the same shape as monty's `for` clause without needing
  a decorator to express it.
