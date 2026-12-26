# Errors and missing

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Partly implemented.

> Monty uses three distinct mechanisms for three distinct problems. Absence is
> a value, uncertainty is a distribution, and failure stops the current cell.

Programs encounter three situations that most languages blur into one or two.
Sometimes the data does not contain a value. Sometimes a value exists, but the
evidence behind it is weak. Sometimes the environment fails. Monty keeps these
three cases separate. This note explains how each mechanism works, why they are
separate, and what gaps remain.

## Absence

A receipt without a tax line has no tax. That absence is a fact about the data,
and Monty represents it directly as a value.

```monty
let receipt = photo.ask({vendor: "str", tax: "num"})
let tax = receipt.tax
if tax == missing {
  print("no tax line")
} else {
  print(tax * 2)
}
```

`missing` is a keyword and a singleton value (`monty/values.py`). The type
`num?` states that a number may be absent. A `num` flows into a `num?` slot
automatically, while a `num?` cannot flow into a `num` slot. That restriction
is the whole point of optional types. Inside an `if` test against `missing`, the
checker narrows `tax` from `num?` to `num` in the `else` branch and to `missing`
in the `then` branch (`monty/check.py:1214-1235`).

Narrowing is intentionally small and predictable. It handles a variable name or a
field path compared to `missing` with `==` or `!=` inside an `if`, including
combinations built with `not`, `and`, and `or`. Writing `r.tax != missing`
rebinds `r` within that branch to a record whose `tax` field is present. If a
branch always exits early, its narrowing remains active for the statements
that follow the `if`.

Why represent absence as a value rather than an exception? Because absence is
common, expected, and local. A program that reads a thousand receipts should
not jump through exception handlers every time a field is blank. Wolfram
Language returns `Missing[]` from lookups, Haskell uses `Maybe`, and Swift
marks every nullable type explicitly with `?`. Monty follows that tradition.

Why use `T?` instead of making every type nullable? When any `num` might be
absent, every use becomes a guess. Hoare called null references his billion-
dollar mistake, and modern languages solve it by encoding absence in the type
system.

Two features make absence convenient to work with in Monty:

First, the literal `missing` has a polymorphic optional type.
`case A.Missing()` returns `OptT(Var())` (`monty/check.py:1310-1313`). That
allows `let x = missing` followed by `x = 3` to infer `num?`, and it allows
`[missing, 1]` to infer `num?[]`. The `OptT` to `OptT` rule in `assignable`
(`monty/types.py:483-486`) lets the two types unify. Meanwhile, the equality
check that rejects `1 == missing` as "can never be missing"
(`monty/check.py:1648-1655`) treats an unbound optional the same way as
`missing`, ensuring that the guard still catches impossible comparisons.

Second, Monty provides a default operator:

```monty
let tax = receipt.tax ?? 0
fn total(t: num?, shipping: num?) -> num {
  return (t ?? 0) + (shipping ?? 0)
}
```

The operator has type `T? ?? T -> T`. Monty evaluates the right-hand side only
when the left-hand side is `missing`. That lazy evaluation avoids running a
fallback that calls a model when the value is already present. The operator is
right-associative, allowing `a ?? b ?? 0` to read cleanly as a chain of
fallbacks. It binds tighter than comparisons and looser than `~`, meaning that
`r.total ?? 0 > 5` parses as `(r.total ?? 0) > 5`. That matches Swift and
Kotlin. By contrast, C# binds `??` looser than `||`, which reads poorly beside
Monty's `and`.

## Uncertainty

A count from a detector, a probability from comparing distributions, and a
region's confidence score all refer to values that exist but have only partial
evidence. Monty represents this uncertainty as `Dist[T]`. The `@` rule refuses
to branch on a distribution unless you supply a confidence level. The README
section "Distributions" and `docs/estimates.md` explain that model in detail.

The key design rule is to keep absence and uncertainty strictly separated. You
SHOULD NOT use `missing` to mean "not sure", and `Dist[T]` SHOULD NOT encode
"absent". A detector that finds nothing returns an empty list rather than
`missing`, and `"car" in photo` with no car present produces `bernoulli(0.00)`
rather than `missing`. The two mechanisms never overlap, and the checker
rejects `Dist[T] == missing`, which is the one place where they could collide.

## Failure

A missing file, an unreachable model server, or invalid JSON from a model are
environmental failures. Monty treats them as hard failures that stop execution.

Each failure is a `MontyError` carrying a message, a line number, and an
optional hint (`monty/errors.py`). Monty has no `try` or `catch`. In a script,
the process prints the message and exits. In a notebook, the cell acts as the
recovery boundary: the failing cell displays the error, every cell that depends
on it becomes `blocked` (`monty/notebook.py:240-243`), and unrelated cells keep
their outputs.

This follows Erlang's "let it crash" philosophy, with the notebook dependency
graph acting as the supervisor. Armstrong argued that code that tries to handle
every failure locally handles most of them badly, whereas a supervisor that
restarts from a known-good state is simpler and more reliable. In Monty, the
known-good state is the dependency closure, and restarting means re-running the
cell. Elm makes a similar choice from the opposite angle: it designs the
language so that runtime exceptions do not arise in normal code and leaves real
failures to the runtime boundary.

Keeping failures outside the value space lets you fix the underlying cause and
rerun. Content-addressed caching of model calls makes reruns cheap because
calls that already succeeded are not repeated.

Whenever a user can fix a failure, the error message SHOULD explain how.
`missing_dep` in `monty/providers/base.py` already suggests either
`uv sync --extra media` or `monty setup`, depending on how Monty was
installed. Every actionable error should follow that pattern.

## Why not the alternatives

**Rust's `Result`.** Every fallible call returns `Result[T, E]`, forcing every
caller to unwrap or propagate errors. That works well when failure is ordinary
data (for example, inside a parser), but poorly for environmental failures such
as missing files. Adding `Result` would also wrap every `find` and `ask` call
in a generic type and force every caller to unwrap it.

**Go's error returns.** A second return value that the compiler does not
enforce relies entirely on discipline. That convention breaks often enough that
separate linters exist to catch ignored errors. Monty prefers rules that the
checker can enforce directly.

**Icon's success and failure.** In Icon, every expression either produces a
value or fails, and failure propagates outward. `img.find("car")[0].text()`
would look concise when no car exists, because the entire expression would
simply fail. However, that merges absence into control flow and hides the
difference between a missing value and a broken operation. In Monty, `missing`
combined with `??` already handles fallback chains concisely without losing
that distinction.

**SQL's `NULL`.** Three-valued logic makes `NULL = NULL` evaluate to unknown.
As a result, `=` behaves counterintuitively and queries constantly need
`IS NULL`. Monty deliberately defines `missing == missing` as `true`. Absence
is an ordinary value and compares like one.

**Zig's error unions.** A type `!T` carries either a value or an error code
from a global set, with no attached payload. That fits systems code where an
error is a code to log, but it fits media extraction poorly. When extraction
fails, the problem lies in the shape of the data, and callers often need the
partial result.

**Koka's and Unison's effects.** Effect types let a function declare which
effects it performs. The checker could then see which functions call a model,
and handlers could retry, cache, or refuse those calls. That is a promising
long-term model for Monty's model calls, and `docs/notebook.md` already
mentions effect and cost metadata. Still, adding an effect system is a large
change for a language of this size, and it addresses cost and provenance more
than failure handling. It can wait.

## Known gaps

Named schemas are strict. `img.ask(Receipt) as Receipt` validates every field
against the declared type. If a required field is absent or malformed, the
extraction fails with an issue that names the offending field.

The inline schema form is less strict. `img.ask({total: "num"})` marks every
field as optional (`monty/methods.py:341-354`). That means a receipt without a
total succeeds as a record with `total == missing`. Worse,
`_schema_from_record` (`monty/media.py:49-59`) converts an invalid number to
`missing`, yet silently coerces any value into a `bool` or `str`. DESIGN.md
forbids silently discarding information, including coercing malformed fields
into plausible-looking values.

The fix is to give inline schemas the same provenance tracking that named
schemas have. Any coercion would then be recorded explicitly rather than
happening silently. That belongs with the schema work described in DESIGN.md
under "Schema-directed model output".

## Sources

- Wolfram Language,
  [Missing](https://reference.wolfram.com/language/ref/Missing.html).
  Represents absence as a value that flows through expressions.
- Haskell,
  [Data.Maybe](https://hackage.haskell.org/package/base/docs/Data-Maybe.html).
  Defines the optional type and `fromMaybe`, the precursor to `??`.
- Apple, The Swift Programming Language,
  [Nil-Coalescing Operator](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/basicoperators/#Nil-Coalescing-Operator).
  Uses `??` with a lazy right-hand side and the precedence that Monty copies.
- Kotlin, [Null safety](https://kotlinlang.org/docs/null-safety.html). Covers
  the Elvis operator `?:` and nullable types in the type checker.
- Microsoft, C# reference,
  [?? and ??= operators](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/operators/null-coalescing-operator).
  Shows the precedence that Monty deliberately avoids.
- Hoare,
  [Null References: The Billion Dollar Mistake](https://www.infoq.com/presentations/Null-References-The-Billion-Dollar-Mistake-Tony-Hoare/)
  (QCon London, 2009).
- Armstrong,
  [Making reliable distributed systems in the presence of software errors](https://erlang.org/download/armstrong_thesis_2003.pdf)
  (PhD thesis, KTH, 2003). Introduces "let it crash" and supervision trees.
- Evan Czaplicki, Elm guide,
  [Error Handling](https://guide.elm-lang.org/error_handling/). Avoids runtime
  exceptions in normal code and handles failures at the boundary.
- The Rust Programming Language,
  [Error Handling](https://doc.rust-lang.org/book/ch09-00-error-handling.html).
  Covers `Result`, `?`, and the distinction between recoverable and
  unrecoverable errors.
- Gerrand, [Error handling and Go](https://go.dev/blog/error-handling-and-go)
  (The Go Blog, 2011).
- Griswold and Griswold,
  [The Icon Programming Language](https://www2.cs.arizona.edu/icon/books.htm)
  (3rd edition, 1996). Covers goal-directed evaluation, success, and failure.
- Codd,
  [Extending the database relational model to capture more meaning](https://doi.org/10.1145/320107.320109)
  (ACM Transactions on Database Systems, 1979). Introduces nulls and
  three-valued logic. See also Date,
  [Database in Depth](https://www.oreilly.com/library/view/database-in-depth/0596100124/)
  (O'Reilly, 2005), chapter 6, for the critique of nulls.
- Zig, [Errors](https://ziglang.org/documentation/master/#Errors). Covers error
  unions and error sets.
- Leijen,
  [Algebraic Effects for Functional Programming](https://www.microsoft.com/en-us/research/publication/algebraic-effects-for-functional-programming/)
  (Microsoft Research, 2016), the
  [Koka book](https://koka-lang.github.io/koka/doc/book.html), and Unison,
  [Abilities](https://www.unison-lang.org/docs/fundamentals/abilities/).
  Presents effect types, the long-term candidate for modelling model calls.
- Bornholt, Mytkowicz and McKinley,
  [Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
  (ASPLOS 2014). Explains why uncertainty deserves a type of its own.
