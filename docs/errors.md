# Errors and missing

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
`else` branch and to `missing` in the `then` branch (`monty/check.py:257-278`).

Narrowing is deliberately small. It works on a bare name compared to
`missing` with `==` or `!=`, inside an `if`, and nowhere else. `r.tax ==
missing` does not narrow, which is why `examples/receipts.monty` binds the
field first.

Why a value and not an exception. Absence is common, expected and local. A
program that reads a thousand receipts does not want control flow to jump
every time a field is blank. Wolfram Language returns `Missing[]` from
lookups, Haskell returns `Maybe`, and Swift makes every nullable type explicit
with `?`. Monty takes the same position.

Why `T?` and not nullable everything. A language where any `num` might be
absent makes every use a guess. Hoare called null references his billion
dollar mistake, and the fix in every language since has been to put absence
in the type.

Two changes would make absence easier to use.

The literal `missing` SHOULD type as a polymorphic optional. Today
`case A.Missing()` returns the type `missing` (`monty/check.py:338-339`), so
`let x = missing` gives `x` a type nothing else can be assigned to. Returning
`OptT(Var())` instead, with an `OptT` to `OptT` rule in `assignable`
(`monty/types.py:94-126`), lets `let x = missing` then `x = 3` infer `num?`,
and lets `[missing, 1]` infer `list[num?]`. The equality rule that rejects
`1 == missing` as "can never be missing" (`monty/check.py:468-475`) must then
treat an unbound optional the same as `missing`, or the guard stops firing.

A default operator SHOULD exist.

```monty
let tax = receipt.tax ?? 0
fn total(t: num?, shipping: num?) -> num {
  return (t ?? 0) + (shipping ?? 0)
}
```

`T? ?? T -> T`. This is now implemented. The right side is evaluated only when the left is missing, so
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
`blocked` (`monty/notebook.py:200-207`), and cells that did not depend on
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

`ask` with a schema types every field optional (`monty/check.py:836`), so a
receipt with no total is a valid record with `total == missing`. DESIGN.md,
"Optionality must be meaningful", says a missing required field is a failed
extraction. There is no required field today, so there is no failed
extraction.

`_coerce_record` (`monty/media.py:49-64`) turns a bad number into `missing`
but turns any value into a `bool` or a `str` without complaint. DESIGN.md,
"It should not silently discard information", forbids coercing malformed
fields into plausible values.

The intended fix follows this note's split. A required field that is absent
or malformed is a failed extraction, so the cell fails with a message naming
the field. An optional field that is absent is `missing`. Coercion, if the
schema asks for it, is recorded in the extraction's provenance. That needs
schema syntax for required fields and an extraction provenance record, and
both belong to the schema work DESIGN.md describes under "Schema-directed
model output".

## Proposed implementation

The two absence changes are small.

- `monty/check.py`. `case A.Missing()` returns `OptT(Var())`. `equality`
  treats an `OptT` whose inner type is an unbound `Var` as `MISSING`.
  `Checker.binary` dispatches `??` to a rule that requires an `OptT` on the
  left, accepts a `T` or a `T?` on the right, and returns `T` or `T?`.
- `monty/types.py`. An `OptT` to `OptT` case in `assignable`, and
  `pretty_type` prints an unbound optional as `missing`.
- `monty/lexer.py`. `??` joins `TWO_CHAR`. The type `num??` stops parsing as
  a double optional, which nothing uses.
- `monty/parser.py`. A right-associative `coalesce` level between comparison
  and `similarity`. `monty/format.py` needs the precedence entry and a
  right-associative case in its parenthesising rule.
- `monty/interp.py`. `??` joins `and` and `or` in the short-circuit branch.
- `monty/lsp.py`. `_word_at` matches two-character operators. A hover entry.
- Tests. `tests/test_lang.py` covers `missing ?? 3`, a record field, and
  laziness of the right side. `tests/test_check.py` covers the polymorphic
  literal, `list[num?]`, the `??` types, the `1 ?? 2` error and the `1 ==
  missing` error. `tests/test_format.py` covers `x ?? 0 > 5` and
  `(a ?? b) ?? c`.
- `examples/tour.monty`. One line, `print(nothing ?? 0)`.
- `editors/`. Four files the list above misses, and every operator since
  has needed all four. `tree-sitter-monty/grammar.js` for the rule and its
  `PREC` entry, `tree-sitter-monty/queries/highlights.scm` for the colour,
  `vscode/syntaxes/monty.tmLanguage.json` for a pattern ordered before any
  rule that would match a prefix of the new spelling, and
  `vim/syntax/monty.vim` for `montyEvidence`. A corpus case in
  `tree-sitter-monty/test/corpus/expressions.corpus` records the grouping,
  and `just grammar-test` proves the grammar and the parser agree.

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
