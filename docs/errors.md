# Errors and missing

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Partly implemented.

> Three different things get three different mechanisms. Absence is a value,
> uncertainty is a distribution, failure stops the cell.

Programs meet three situations that most languages blur into one or two. The
data does not have a value. The data has a value but the evidence is weak.
The world broke. Monty keeps them apart, and this note says how, why, and
what is still missing.

## Absence

A receipt with no tax line has no tax. That is a fact about the data, and
monty represents it as a value.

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
`num?` says a value may be absent. A `num` flows into a `num?` slot without
ceremony. A `num?` does not flow into a `num` slot, and that refusal is the
whole discipline. The checker narrows `tax` from `num?` to `num` in the
`else` branch and to `missing` in the `then` branch (`monty/check.py:1214-1235`).

Narrowing is deliberately small. It works on a name or a field path
compared to `missing` with `==` or `!=`, inside an `if`, and on `not`,
`and` and `or` over those. `r.tax != missing` rebinds `r` in the branch to
a record whose `tax` is present, and a branch that always departs leaves
its narrowing behind for the statements after the `if`.

Why a value and not an exception. Absence is common, expected and local. A
program that reads a thousand receipts does not want control flow to jump
every time a field is blank. Wolfram Language returns `Missing[]` from
lookups, Haskell returns `Maybe`, and Swift makes every nullable type explicit
with `?`. Monty takes the same position.

Why `T?` and not nullable everything. A language where any `num` might be
absent makes every use a guess. Hoare called null references his billion
dollar mistake, and the fix in every language since has been to put absence
in the type.

Two things make absence easier to use, and the language has both.

The literal `missing` types as a polymorphic optional. `case A.Missing()`
returns `OptT(Var())` (`monty/check.py:1310-1313`), so `let x = missing`
followed by `x = 3` infers `num?`, and `[missing, 1]` infers `num?[]`. The
`OptT` to `OptT` rule in `assignable` (`monty/types.py:483-486`) is what lets
the two meet. The equality rule that rejects `1 == missing` as "can never be
missing" (`monty/check.py:1648-1655`) treats an unbound optional the same as
`missing`, so the guard still fires.

A default operator.

```monty
let tax = receipt.tax ?? 0
fn total(t: num?, shipping: num?) -> num {
  return (t ?? 0) + (shipping ?? 0)
}
```

`T? ?? T -> T`. The right side is evaluated only when the left is missing, so
a default that calls a model does not run when the value is present. It is
right-associative so `a ?? b ?? 0` reads as a chain of fallbacks. It binds
tighter than the comparisons and looser than `~`, so `r.total ?? 0 > 5` is
`(r.total ?? 0) > 5`. That matches Swift and Kotlin. C# binds `??` looser than
`||`, which reads badly with monty's `and`.

## Uncertainty

A count from a detector, a probability from a comparison of distributions, a
region's evidence. The value exists, and the evidence for it is partial.
Monty represents this as `Dist[T]`, and the `@` rule refuses a branch on it
without a confidence level. README "Distributions" and `docs/estimates.md`
cover it.

The rule that matters here is the boundary. `missing` SHOULD NOT encode "not
sure", and `Dist[T]` SHOULD NOT encode "absent". A detector that finds
nothing returns an empty list, not `missing`, and `"car" in photo` with no
car is `bernoulli(0.00)`, not `missing`. The two mechanisms never meet, and
the checker forbids the one place they could, `Dist[T] == missing`.

## Failure

The file is not there. The model server is down. The model returned text
that is not JSON. These are facts about the machine, and monty treats them
as failures that stop the program.

A failure is a `MontyError` with a message, a line and an optional hint
(`monty/errors.py`). There is no `try` and no `catch`. In a script, the
process exits with the message. In a notebook, the cell is the recovery
boundary. The failing cell shows the error, every later cell in the run is
`blocked` (`monty/notebook.py:240-243`), and cells that did not depend on
the failure keep their outputs.

This is Erlang's let-it-crash with the notebook graph as the supervisor.
Armstrong's argument was that code which tries to handle every failure
locally handles most of them wrong, and that a supervisor which restarts a
known-good state is simpler and more often correct. Monty's known-good state
is the dependency closure, and "restart" is "run the cell again". Elm makes
the same bet from the other side, by designing the language so that runtime
exceptions cannot happen, and leaving real failures to the boundary.

A program keeps the failure out of the value space, fixes the cause and
reruns. The runtime helps, because content-addressed caching of model calls
means a rerun repeats no call that already succeeded.

Failure messages SHOULD carry a fix. `missing_dep` in
`monty/providers/base.py` already says `uv sync --extra media` or `monty
setup` depending on how monty was installed. Every failure a user can repair
should read like that.

## Why not the alternatives

Rust's `Result`. Every fallible call returns `Result[T, E]` and every caller
unwraps or propagates. It is the right design when failure is data, as in a
parser, and the wrong one when failure is environmental, as in a missing
file. Monty's failures are environmental. `Result` would also put a generic
type on every `find` and `ask`, and even with `fn f[T]` generics a
`Result` forces every caller to unwrap.

Go's error returns. A second return value the compiler does not check. The
language relies on convention, and the convention fails often enough that
linters exist to enforce it. Monty prefers a rule the checker can enforce.

Icon's success and failure. An expression either produces a value or fails,
and failure propagates through the enclosing expression. `img.find("car")[0].
text()` would fail as a whole when there is no car, which is short to write.
But it folds absence into control flow, so a reader cannot tell a missing
value from a failed operation, and `missing` with `??` already covers the
chain case once the default operator exists.

SQL's `NULL`. Three-valued logic where `NULL = NULL` is unknown, so `=`
lies and every query needs `IS NULL`. Monty's `missing == missing` is `true`
on purpose. Absence is a value and it compares like one.

Zig's error unions. `!T` is a value or an error code from a global set, with
no payload. Right for systems code where an error is a number to log. Wrong
for media extraction, where the problem is the shape of the data and the
program needs the partial result.

Koka's and Unison's effects. A function's type says which effects it
performs, so "this calls a model" would be visible to the checker and a
handler could retry, cache or refuse. This is the right long-term model for
monty's model calls, and `docs/notebook.md` already asks for effect and cost
metadata. It is a large addition for a language this size, and it is about
cost and provenance rather than failure. It waits.

## Known gaps

A named schema is strict. `img.ask(Receipt) as Receipt` validates against the
declared type, so a required field that is absent or malformed is a failed
extraction with an issue naming the field.

The inline schema form is not. `img.ask({total: "num"})` types every field
optional (`monty/methods.py:341-354`), so a receipt with no total is a valid
record with `total == missing`. `_schema_from_record` (`monty/media.py:49-59`)
turns a bad number into `missing` but turns any value into a `bool` or a
`str` without complaint. DESIGN.md, "It should not silently discard
information", forbids coercing malformed fields into plausible values.

The fix is to give the inline form the same provenance the named form has,
so a coercion is recorded rather than silent. That belongs to the schema
work DESIGN.md describes under "Schema-directed model output".

## Sources

- Wolfram Language,
  [Missing](https://reference.wolfram.com/language/ref/Missing.html).
  Absence as a value that flows through computation.
- Haskell,
  [Data.Maybe](https://hackage.haskell.org/package/base/docs/Data-Maybe.html).
  The optional type and `fromMaybe`, the ancestor of `??`.
- Apple, The Swift Programming Language,
  [Nil-Coalescing Operator](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/basicoperators/#Nil-Coalescing-Operator).
  `??` with a lazy right side and the precedence monty copies.
- Kotlin, [Null safety](https://kotlinlang.org/docs/null-safety.html). The
  Elvis operator `?:` and nullable types in the checker.
- Microsoft, C# reference,
  [?? and ??= operators](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/operators/null-coalescing-operator).
  The precedence monty does not copy.
- Hoare,
  [Null References: The Billion Dollar Mistake](https://www.infoq.com/presentations/Null-References-The-Billion-Dollar-Mistake-Tony-Hoare/)
  (QCon London, 2009).
- Armstrong,
  [Making reliable distributed systems in the presence of software errors](https://erlang.org/download/armstrong_thesis_2003.pdf)
  (PhD thesis, KTH, 2003). Let it crash and supervision.
- Evan Czaplicki, Elm guide,
  [Error Handling](https://guide.elm-lang.org/error_handling/). No runtime
  exceptions, failure as data at the boundary.
- The Rust Programming Language,
  [Error Handling](https://doc.rust-lang.org/book/ch09-00-error-handling.html).
  `Result`, `?` and the recoverable versus unrecoverable split.
- Gerrand, [Error handling and Go](https://go.dev/blog/error-handling-and-go)
  (The Go Blog, 2011).
- Griswold and Griswold,
  [The Icon Programming Language](https://www2.cs.arizona.edu/icon/books.htm)
  (3rd edition, 1996). Goal-directed evaluation, success and failure.
- Codd,
  [Extending the database relational model to capture more meaning](https://doi.org/10.1145/320107.320109)
  (ACM Transactions on Database Systems, 1979). Nulls and three-valued
  logic, and Date,
  [Database in Depth](https://www.oreilly.com/library/view/database-in-depth/0596100124/)
  (O'Reilly, 2005), chapter 6, on why they should not exist.
- Zig, [Errors](https://ziglang.org/documentation/master/#Errors). Error
  unions and error sets.
- Leijen,
  [Algebraic Effects for Functional Programming](https://www.microsoft.com/en-us/research/publication/algebraic-effects-for-functional-programming/)
  (Microsoft Research, 2016), the
  [Koka book](https://koka-lang.github.io/koka/doc/book.html), and Unison,
  [Abilities](https://www.unison-lang.org/docs/fundamentals/abilities/).
  Effects in types, the long-term model for model calls.
- Bornholt, Mytkowicz and McKinley,
  [Uncertain\<T\>](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
  (ASPLOS 2014). Why uncertainty is a type of its own.
