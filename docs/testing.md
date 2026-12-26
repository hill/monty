# Tests

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented.

> Tests belong next to the code that they check. A table of test cases is an
> ordinary loop rather than a decorator.

`docs/notebook.md` already assumed that small expected values used as
regression tests would be written as ordinary Monty assertions. Previously,
Monty had no assertions and no test blocks. This note introduces both.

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

`monty test` runs every test block under the current directory, while
`monty run` skips them. `monty lint` still checks test blocks. If a test fails
to type-check, you catch a compile error before the suite runs.

## Why it is in the language

Against the `DESIGN.md` checklist, three criteria apply. First, the checker
must understand a test block because its body is type-checked, exports no
names, and binds its case variables from a pattern. Second, test blocks change
how code is evaluated because `monty run` skips what `monty test` executes.
Third, editor tooling benefits: an editor can list tests as document symbols
and offer to run an individual test.

A library could not implement this cleanly. An `assert` function would receive
only an evaluated `bool` and could not print the expression that produced it,
and no library could tell `monty run` to skip a test call.

## Parameterized cases

The `for` clause uses Monty's ordinary loop syntax. It reuses the same
`pattern()` parser, the same binding rules, and the same runtime destructuring
as `for x in xs`. As a result, record patterns, list patterns, renaming, and
`...rest` all work without any extra machinery.

Each case runs as a separate test, identified by its canonical display value:

```text
owed subtracts a discount {discount: 20, want: 0}
```

Table cases are usually records rather than tuples because Monty lists are
homogeneous and most test tables mix types. When every case has the same type,
you can use a plain variable instead:
`test "is positive" for n in [1, 2, 3] { assert n > 0 }`.

## Assertions

Because `assert` is a statement, a failure can show the exact source expression
that failed. A failed comparison prints both sides. A failed `and` identifies
the conjunct that evaluated to false. A failed `not` prints the unexpected
value.

```text
error (line 14): assert add(a, b) == want
  left:  0
  right: 1
```

The condition follows the same rule as `if`. That means
`assert gauss(1, 1) > 0` is rejected with the familiar message
"branching on a distribution without a confidence level" and its `@` fix-it.
You can also use `assert` outside a test block, where a failure stops the
program normally.

`assert fails { ... }` passes when the block raises an error. Because Monty has
no `try` statement, this is the only way to test error paths—which make up much
of what marshalling and driver tests need to verify.

`a near b` checks approximate equality for numbers and durations. Numbers in
Monty are floating-point values, which means that `0.1 + 0.2 == 0.3` evaluates
to false even though both sides print as `0.3`. The default tolerance is one
part in a million relative to the larger value, with a floor of 1e-12 to handle
comparisons against zero. That default suits floating-point arithmetic, not
sampled statistics where deviation comes from randomness. Consequently,
`assert mean(commute) near 30` fails unless you write an explicit tolerance
such as `assert mean(commute) near 30 within 2`. Just like `==`, a failed
`assert a near b` prints both sides. Exact `==` remains the right choice for
counts, indices, and strings. See [`docs/near.md`](near.md) for the full
design, including why `"cat" near "kitten"` is refused in favour of
`"cat" ~ "kitten" > 0.8`.

## Setup

`before` and `after` blocks run around each test inside that test's own scope.
Any name that `before` declares is visible inside the test body:

```monty
before { let db = memory() }
after  { close(db) }
```

The `after` block runs even if the test body fails. That makes it reliable for
cleaning up handles in a language without `defer`. Both `before` and `after`
must appear above the first test in the file so that you can read from top to
bottom and immediately see what is in scope.

## Rules

1. `monty run` SHOULD skip tests, and `monty lint` SHOULD check them. A test
   that fails to compile is a broken program rather than a failing test.
2. A test SHOULD NOT export names. Its body runs inside a child scope of the
   module scope.
3. A test SHOULD NOT assign to a module-level name. Because `Env.set` walks
   parent scopes, an assignment would leak into later tests. Reading
   module-level values is fine and expected.
4. A test's random seed SHOULD depend only on its file path and its display
   name. Monty sets `sha256(path + "\0" + display name)` before each test
   body. As a result, a distribution drawn inside one test keeps the exact same
   samples even when you edit an unrelated test. The notebook seeds from the
   whole-file revision (`monty/notebook.py:176-181`). Tests deliberately avoid
   that approach because a test whose result changes when a neighbouring test
   changes is unreliable.
5. One failing test SHOULD NOT block the remaining tests. Unlike notebook
   cells (where a failure blocks dependent cells), tests are independent by
   design.
6. `test` and `assert` are reserved keywords. `before`, `after`, and `fails`
   are contextual: the parser recognises them only in positions where nothing
   else can appear, because they are common, useful variable names.
7. In an interactive terminal, the runner displays one row per file and adds a
   green dot or a red cross as each test finishes, followed by failure details
   and a final summary. If a file cannot start at all, the runner marks it as
   "did not run" to distinguish a broken environment from a failing assertion.
   When output is piped, the runner emits plain text to keep captured output
   stable. Setting `MONTY_COLOR=1` forces colour output, and `NO_COLOR`
   overrides all colour settings.

## Limitations

`monty test` parses each file first and skips any file that contains no test
blocks. Running the test suite therefore does not execute every program in the
repository. For files that do contain tests, Monty executes the top level once
before running the tests so that the tests can read module-level definitions.

In-place mutation of a shared list or record can still leak between tests,
because rule 3 prevents rebinding rather than mutation.

## Sources

- Beck, [Simple Smalltalk Testing: With Patterns](https://web.archive.org/web/20150315073817/http://www.xprogramming.com/testfram.htm)
  (1994). Introduces the xUnit pattern and argues for keeping tests alongside
  the code that they check.
- Zig, [Zig Test](https://ziglang.org/documentation/master/#Zig-Test).
  Uses `test "name" { ... }` as a top-level declaration that runs only under
  the test runner. Monty adopts this syntax.
- The Rust Programming Language,
  [How to Write Tests](https://doc.rust-lang.org/book/ch11-01-writing-tests.html).
  Places tests in the same file as code, uses `#[cfg(test)]` to omit them from
  normal builds, and provides `#[should_panic]`, the precursor to
  `assert fails`.
- pytest,
  [Parametrizing tests](https://docs.pytest.org/en/stable/how-to/parametrize.html)
  and
  [Assertion introspection](https://docs.pytest.org/en/stable/how-to/assert.html).
  Models parameterized test tables and printing the values behind a failed
  comparison.
- Go, [Testing](https://pkg.go.dev/testing) and the table-driven test idiom,
  which matches Monty's `for` clause without requiring a decorator.
