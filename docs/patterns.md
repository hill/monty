# Pattern matching

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented, with the notes at the end.

> A pattern specifies what shape a value must have and binds its parts to
> names. The checker proves that your arms handle every possible shape.

Monty programs unpack three kinds of values constantly: records returned by
`ask` (where some fields may be `missing`), lists returned by `find` (which may
be empty), and optional values (which `if x == missing` narrows one name or one
field at a time). Each case checks a shape and then binds values from it, yet
previously each one needed a different idiom. `match` unifies them into one
construct.

```monty
let receipt = photo.ask({vendor: "str", total: "num", tax: "num"})

match receipt {
  {total: missing} => print("unreadable receipt")
  {vendor: "ACME", total: t} => print("ACME", t)
  {total: t, tax: missing} => print("no tax on", t)
  {total: t, tax: x} if x > t => print("tax exceeds total")
  {total: t, tax: x} => print(t + x)
}

match photo.find("car") @ 0.8 {
  [] => print("no cars")
  [only] => print("one car", only)
  [first, ..rest] => print(len(rest) + 1, "cars, nearest", first)
}

let {vendor, total} = receipt
```

## Syntax

`match` is an expression that takes a subject and a block of arms, with one arm
per line. Each arm consists of a pattern, an optional guard, `=>`, and an
expression or block. Monty tries the arms in order and evaluates the first arm
that matches.

Using `=>` instead of `->` keeps match arms visually separate from function
return types, which already use `->`. Rust, Scala, and Elixir use either `=>`
or `->` for arms; Rust's `=>` reads most clearly beside Monty's
`fn f() -> num`.

`let` accepts an irrefutable pattern. Statements such as
`let {vendor, total} = receipt` and `let [first, second] = pair` bind fields
and elements directly. A refutable pattern in `let`—for example,
`let [first, ...rest] = hits` on a list that might be empty—is a checker error
with the hint "use match".

## Patterns

| Pattern | Matches | Binds |
|---|---|---|
| `_` | anything | nothing |
| `name` | anything | `name` |
| `3`, `"car"`, `true`, `3.5s` | an equal value | nothing |
| `missing` | the absent value | nothing |
| `{vendor: "ACME", total: t}` | a record with at least those fields | `t` |
| `{vendor, total}` | shorthand for `{vendor: vendor, total: total}` | both |
| `[]`, `[a, b]` | a list of exactly that length | elements |
| `[first, ...rest]` | a list of at least one element | `first`, `rest` |
| `(row, col)` | a tuple, one sub-pattern per position | the positions |
| `[..., last]` | a list of at least one element | `last` |
| `p or q` | either pattern, same bindings on both sides | the shared names |
| `p if cond` | `p`, when the guard holds | as `p` |

Record patterns are open: a pattern lists only the fields that it needs and
ignores any extras. Extraction schemas grow over time, and your program should
not break whenever a provider returns an additional field. Rust requires `..`
to opt into open patterns. Monty makes open matching the default, following
Python and Elixir, because closed record patterns serve little purpose when
records come from models.

Or-patterns use the keyword `or` rather than `|`, because `|` already denotes
conditioning in Monty. Both sides of an `or` pattern must bind the same names
with the same types.

Patterns can nest arbitrarily. For example, `{items: [first, ..]}` reaches into
a list inside a record.

You cannot match directly against a `Dist[T]`, a `Region`, or a `Clip`. A
distribution has no single concrete shape to test, so you must collapse it
first—using `@` for a list of detections or `p()` for a probability. This is
the branching rule applied to `match`, and the checker reports the same hint.

## Typing and exhaustiveness

The checker types the subject and then checks each arm against it. Every bound
name receives the type of the sub-value that it matches. In `{total: t}` on a
`{total: num?}` record, `t` has type `num?`, while `{total: missing}` runs only
when that field is absent. Matching `missing` in one arm and a variable in a
later arm narrows the variable to `num`, matching what `if x == missing`
already does for a name or a field path (`monty/check.py:1214-1235`).

Every `match` must be exhaustive. The checker inspects all arms and reports the
first shape that no arm covers, formatted as a pattern:

```text
error (line 12): match does not cover {total: num, tax: num}
  try: add an arm, or end with _ => ...
```

Exhaustiveness rules depend on the subject's type. A `bool` requires both
`true` and `false` (or a wildcard). An optional `T?` requires `missing` and
either a binding or a wildcard. A list requires an arm for `[]` and an arm with
`..` (or a wildcard). A record is exhaustive when every field is covered.
Literals for `num` and `str` can never exhaust their types, which means that a
match on numbers or strings must end with a wildcard or a binding.

When a `match` is used as an expression, every arm must produce the same type.
When it is used as a statement, Monty discards the arm values. A block arm
returns its trailing expression, just like a function body.

Unreachable arms are errors. An arm that earlier arms completely cover is
almost certainly a bug, and Maranget's algorithm detects unreachable arms in
the same pass that checks exhaustiveness.

## Rules

1. A `match` SHOULD be exhaustive, and the checker SHOULD name the first
   missing shape. That guarantee is the main reason to choose `match` over a
   chain of `if` statements.
2. Record patterns SHOULD be open, because extraction results frequently gain
   fields over time.
3. Patterns SHOULD NOT test distributions or evidence directly. Collapse them
   first.
4. `let` SHOULD accept only irrefutable patterns. A refutable `let` introduces
   a hidden crash, and Rust's `let else` would add a second construct that
   Monty does not need.
5. Patterns SHOULD NOT call functions or run arbitrary code. Computation
   belongs in guards, which are ordinary `bool` expressions.
6. The formatter SHOULD print one arm per line and align arms on `=>`, matching
   how it formats statements.

Measured against the DESIGN.md decision checklist, pattern matching is a
general need for programs that handle extracted records and detection lists.
The checker must understand patterns in order to prove exhaustiveness, and a
library cannot provide field narrowing. It is the one feature in these notes
that is general-purpose rather than media-specific, and it earns its place by
making `missing` practical to work with.

## Proposed implementation

- `monty/lexer.py`: Add `match` to `KEYWORDS`, and add `=>` and `..` to
  `TWO_CHAR`. `_` already lexes as a `NAME` and stays that way; the parser
  recognises it as a wildcard in pattern position.
- `monty/ast.py`: Add `Match(subject, arms)`, `Arm(pattern, guard, body)`, and
  a `Pattern` family (`PWild`, `PBind(name)`, `PLit(value)`, `PMissing`,
  `PRecord(fields)`, `PList(items, rest)`, `POr(left, right)`). Add a
  `pattern` alternative to `name` on `Let`.
- `monty/parser.py`: Handle `match` in both `statement` and `primary`, add a
  `pattern` entry point, and let `let` accept `{` or `[` after the keyword.
- `monty/format.py`: Format the new nodes with one arm per line.
- `monty/check.py`: Add a `match` rule that types the subject, checks each
  pattern with a `pattern` helper that returns its bindings, pushes those
  bindings and narrowing facts into the arm's scope, checks any guard as a
  `bool`, and unifies the arm types. Add an `exhaustive` helper implementing
  Maranget's usefulness check over a small set of constructors (`true`/`false`,
  `missing`/present, empty/non-empty list, record fields, and wildcard). Treat
  literal patterns as never exhaustive.
- `monty/interp.py`: Evaluate `Match` by trying each arm in order using a
  `match_pattern(pattern, value)` helper that returns a binding dictionary or
  `None`. Update `Let` to bind all names produced by a pattern.
- `monty/cells.py`: Teach `_walk_statements` and `_walk_expression` about the
  new nodes so that cell definitions and references remain accurate.
- `monty/lsp.py`: Add `match` to `KEYWORDS`, and emit document symbols for
  destructuring `let` bindings.
- TextMate grammar: Add `match`, `=>`, and `..`.
- Tests: `tests/test_lang.py` tests every pattern kind, guards, or-patterns,
  nested patterns, first-arm-wins semantics, list rest bindings, and
  destructuring `let`. `tests/test_check.py` tests exhaustiveness errors for
  `bool`, `T?`, lists, and records; unreachable arm errors; field narrowing
  across `{tax: missing}` and `{tax: x}`; the "collapse first" error on a
  `Dist` subject; refutable `let` errors; and arm type unification.
  `tests/test_format.py` tests arm layout.
- `examples/receipts.monty`: Replace the `if amount == missing` block with a
  `match` on the record, which is the motivating example.

## Sources

- Burstall, MacQueen and Sannella,
  [HOPE: An experimental applicative language](https://doi.org/10.1145/800087.802799)
  (LISP and Functional Programming, 1980). The first language to combine
  pattern matching over user-defined data types with exhaustiveness checking.
- Milner, Tofte, Harper and MacQueen,
  [The Definition of Standard ML (Revised)](https://mitpress.mit.edu/9780262631815/the-definition-of-standard-ml/)
  (MIT Press, 1997). Defines the semantics of patterns, `match`, and
  irrefutable bindings that later languages follow.
- Maranget,
  [Warnings for pattern matching](http://moscova.inria.fr/~maranget/papers/warn/warn.pdf)
  (Journal of Functional Programming, 2007). Presents the usefulness algorithm
  that checks exhaustiveness and detects unreachable arms.
- The Rust Programming Language,
  [Patterns and Matching](https://doc.rust-lang.org/book/ch19-00-patterns.html).
  Covers refutable versus irrefutable patterns, `..` in structs, guards, and
  exhaustive `match`.
- Swift,
  [Patterns](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/patterns/).
  Shows optional patterns and `case let` as a model for matching `missing`.
- Python, [PEP 635, the motivation and rationale for structural pattern matching](https://peps.python.org/pep-0635/)
  and [PEP 636, the structural pattern matching tutorial](https://peps.python.org/pep-0636/).
  Explains open mapping patterns and first-match semantics in a dynamic
  language.
- Erlang,
  [Pattern Matching](https://www.erlang.org/doc/system/patterns.html), and
  Elixir,
  [Pattern matching](https://hexdocs.pm/elixir/pattern-matching.html).
  Demonstrates matching as binding and open map patterns.
- OCaml, [Patterns](https://ocaml.org/manual/5.2/patterns.html). Gives the full
  grammar for or-patterns and nested patterns.
- Scala, [Pattern Matching](https://docs.scala-lang.org/tour/pattern-matching.html).
  Shows `match` as an expression with `=>` arms.

## Implementation notes

The irrefutable subset shipped before `match`, with two deliberate choices:

1. Rest patterns use `...` instead of `..` to match the existing record spread
   syntax (`{...receipt, seen: 3s}`). One operator handles both gathering and
   spreading.
2. A length mismatch in `let [a, b] = xs` fails at run time rather than failing
   in the checker. That deviates from rule 4 above. The rationale is that
   `let [a, b] = xs` is shorthand for `let a = xs[0]` and `let b = xs[1]`, and
   out-of-range indexing is already a runtime error. `match` remains the
   statically checked path once implemented.

When `match` itself landed, it added three more decisions:

3. A brace immediately after `=>` opens a block. If an arm returns a record
   literal, wrap it in parentheses. Blocks return their trailing expression.
4. `_` acts as a wildcard only in refutable position. In `let`, `for`, and
   function parameters, it remains an ordinary variable name.
5. A postfix `(` or `[` must begin on the same line as the expression that it
   extends. That rule lets one arm's expression end cleanly before the next
   arm's list pattern begins. `yield` cannot suspend inside a `match` arm; use
   `if` instead.

Destructuring works in `let`, in function parameters
(`fn line_total({qty, unit}: Item)`), and in `for` loops
(`for {id, total} in orders`). Record patterns are open, support renaming with
`field: name`, and gather remaining fields with `...rest`. List patterns match
exact lengths or use a trailing `...rest`. Tuple patterns such as `(row, col)`
must name every position and do not allow `...rest`, because a tuple's width is
part of its type.
