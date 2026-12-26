# Pattern matching

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented, with the notes at the end.

> A pattern says what shape a value must have and names the parts. The
> checker proves that every shape is handled.

Monty programs take apart three kinds of value all the time. A record from
`ask`, where some fields may be `missing`. A list from `find`, which may be
empty. An optional, which `if x == missing` narrows one name or one field
at a time. Each of these is a shape test followed by a binding, and today
each needs a different idiom. `match` gives them one.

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

A `match` is an expression. It takes a subject and a block of arms, one per
line. Each arm is a pattern, an optional guard, `=>`, then an expression or
a block. The arms are tried in order and the first that matches wins.

`=>` rather than `->` keeps arms visually distinct from function return
types, which already use `->`. Rust, Scala and Elixir all use `=>` or `->`
for arms, and Rust's choice reads best beside monty's `fn f() -> num`.

`let` accepts an irrefutable pattern. `let {vendor, total} = receipt` and
`let [first, second] = pair` bind fields and elements. A refutable pattern
in `let`, such as `let [first, ...rest] = hits` on a list that may be empty,
is a checker error with the hint "use match".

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

Record patterns are open. A pattern names the fields it needs and ignores
the rest, because extraction schemas grow and a program should not break
when a provider returns one more field. Rust requires `..` to say this.
Monty makes it the default, as Python and Elixir do, because closed record
patterns have no use in a language whose records come from models.

Or-patterns use the word `or`, not `|`, because `|` is conditioning in
monty. Both sides must bind the same names with the same types.

Patterns nest. `{items: [first, ..]}` reaches into a list inside a record.

Patterns never test a `Dist[T]`, a `Region` or a `Clip` directly. A
distribution has no single shape to test, so the subject must be collapsed
first, with `@` for a list of detections or `p()` for a probability. This is
the branching rule again, applied to `match`. The checker says so with the
same hint.

## Typing and exhaustiveness

The checker types the subject and then each arm. Bindings take the type of
the part they match, so in `{total: t}` on a `{total: num?}` record `t` is
`num?`, and in `{total: missing}` the arm only fires when the field is
absent. Matching `missing` in one arm and a name in a later arm narrows the
name to `num`, which is what `if x == missing` does for a name or a field
path today (`monty/check.py:1214-1235`), one at a time.

Every `match` must be exhaustive. The checker walks the arms and reports
the first shape no arm covers, in the notation of the patterns.

```text
error (line 12): match does not cover {total: num, tax: num}
  try: add an arm, or end with _ => ...
```

Exhaustiveness is decided per type. A `bool` needs `true` and `false` or a
wildcard. A `T?` needs `missing` and a binding or wildcard. A list needs an
arm for the empty list and an arm with `..`, or a wildcard. A record is
exhaustive when its fields are. Literals for `num` and `str` never exhaust
their type, so a match on them ends with a wildcard or a binding.

As an expression, every arm must have the same type, or the match is used as
a statement and the arm values are discarded. An arm that is a block returns
its trailing expression, as a function body does.

Unreachable arms are an error. An arm that a previous arm fully covers is a
mistake, and Maranget's algorithm finds it in the same pass as
exhaustiveness.

## Rules

1. A `match` SHOULD be exhaustive, and the checker SHOULD name the missing
   shape. This is the whole reason to prefer `match` over a chain of `if`.
2. Record patterns SHOULD be open. Extraction results gain fields.
3. Patterns SHOULD NOT test distributions or evidence. Collapse first.
4. `let` SHOULD accept only irrefutable patterns. A refutable `let` is a
   hidden crash, and Rust's `let else` is a second construct monty does not
   need.
5. Patterns SHOULD NOT call functions or run code. A guard is the place for
   computation, and guards are ordinary `bool` expressions.
6. The formatter SHOULD print one arm per line, aligned on `=>`, as it prints
   one statement per line today.

Against the DESIGN.md decision checklist, matching is a general property
of programs over extracted records and detection lists, the checker must
understand it to prove exhaustiveness, and the narrowing it gives on fields
cannot come from a library. It is the one feature in these notes that is
general-purpose rather than media-specific, and it earns its place by
making `missing` usable.

## Proposed implementation

- `monty/lexer.py`. `match` joins `KEYWORDS`. `=>` and `..` join `TWO_CHAR`.
  `_` lexes as a `NAME` today and stays one, the parser treats it as a
  wildcard in pattern position.
- `monty/ast.py`. New nodes `Match(subject, arms)`, `Arm(pattern, guard,
  body)` and a `Pattern` family, `PWild`, `PBind(name)`, `PLit(value)`,
  `PMissing`, `PRecord(fields)`, `PList(items, rest)`, `POr(left, right)`.
  `Let` gains a `pattern` alternative to `name`.
- `monty/parser.py`. `match` in `statement` and in `primary`, a `pattern`
  entry point, and `let` accepting `{` or `[` after the keyword.
- `monty/format.py`. Printing for the new nodes, one arm per line.
- `monty/check.py`. A `match` rule that types the subject, checks each
  pattern against it with a `pattern` function that returns bindings,
  pushes those bindings and the narrowing for the arm, checks the guard as
  a `bool`, and unifies the arm types. An `exhaustive` function that
  implements Maranget's usefulness check over a small space of constructors,
  `true`/`false`, `missing`/present, empty/non-empty list, record fields,
  and a wildcard. Literal patterns count as never exhaustive.
- `monty/interp.py`. `eval` for `Match` tries arms in order with a
  `match_pattern(pattern, value)` that returns a binding dict or `None`.
  `Let` with a pattern binds every name.
- `monty/cells.py`. `_walk_statements` and `_walk_expression` learn the new
  nodes, so cell definitions and references stay right.
- `monty/lsp.py`. `match` in `KEYWORDS`, and document symbols for
  destructuring `let`.
- The TextMate grammar. `match`, `=>` and `..`.
- Tests. `tests/test_lang.py` covers each pattern kind, guards,
  or-patterns, nested patterns, first-arm-wins, list rest binding and
  destructuring `let`. `tests/test_check.py` covers exhaustiveness errors
  for `bool`, `T?`, lists and records, the unreachable arm error, field
  narrowing through `{tax: missing}` then `{tax: x}`, the "collapse first"
  error on a `Dist` subject, the refutable `let` error, and arm type
  unification. `tests/test_format.py` covers the arm layout.
- `examples/receipts.monty`. Replace the `if amount == missing` block with
  a `match` on the record, which is the motivating case.

## Sources

- Burstall, MacQueen and Sannella,
  [HOPE: An experimental applicative language](https://doi.org/10.1145/800087.802799)
  (LISP and Functional Programming, 1980). The first language with pattern
  matching over user-defined data types and exhaustiveness checking.
- Milner, Tofte, Harper and MacQueen,
  [The Definition of Standard ML (Revised)](https://mitpress.mit.edu/9780262631815/the-definition-of-standard-ml/)
  (MIT Press, 1997). The semantics of patterns, match and irrefutable
  bindings that every later design copies.
- Maranget,
  [Warnings for pattern matching](http://moscova.inria.fr/~maranget/papers/warn/warn.pdf)
  (Journal of Functional Programming, 2007). The usefulness algorithm that
  decides exhaustiveness and finds unreachable arms.
- The Rust Programming Language,
  [Patterns and Matching](https://doc.rust-lang.org/book/ch19-00-patterns.html).
  Refutable versus irrefutable patterns, `..` in structs, guards and
  exhaustive `match`.
- Swift,
  [Patterns](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/patterns/).
  Optional patterns and `case let` as the model for matching `missing`.
- Python, [PEP 635, the motivation and rationale for structural pattern matching](https://peps.python.org/pep-0635/)
  and [PEP 636, the structural pattern matching tutorial](https://peps.python.org/pep-0636/).
  Open mapping patterns and the argument for first-match semantics in a
  dynamic language.
- Erlang,
  [Pattern Matching](https://www.erlang.org/doc/system/patterns.html), and
  Elixir,
  [Pattern matching](https://hexdocs.pm/elixir/pattern-matching.html).
  Matching as binding, and open map patterns.
- OCaml, [Patterns](https://ocaml.org/manual/5.2/patterns.html). The full
  grammar of or-patterns and nested patterns.
- Scala, [Pattern Matching](https://docs.scala-lang.org/tour/pattern-matching.html).
  `match` as an expression with `=>` arms.

## Implementation notes

The irrefutable subset landed ahead of `match`, with two decisions.

1. Rest is spelled `...`, not `..`, matching the record spread
   `{...receipt, seen: 3s}` that already exists. One gather-and-spread
   operator, both directions.
2. A length mismatch in `let [a, b] = xs` is a runtime failure, not a
   checker error. This deviates from rule 4 above, and the argument is that
   `let [a, b] = xs` is sugar for `let a = xs[0]` and friends, and
   indexing out of range is already a runtime failure. `match` remains
   the checked path once it exists.

`match` landed with three more decisions.

3. A brace after `=>` opens a block, so an arm that yields a record needs
   parentheses. Blocks return their trailing expression.
4. `_` is a wildcard only in refutable position. In `let`, `for` and
   parameters it stays an ordinary name.
5. A postfix `(` or `[` must open on the line it extends, which is what
   lets one arm's expression end where the next arm's list pattern
   starts. `yield` cannot suspend inside an arm, use `if`.

Destructuring works in `let`, in parameters
(`fn line_total({qty, unit}: Item)`), and in `for` loops
(`for {id, total} in orders`). Record patterns are open, rename with
`field: name`, and gather with `...rest`. List patterns take exact
lengths or a trailing `...rest`. A tuple pattern, `(row, col)`, names
every position and has no `...rest`, because a tuple's width is part of
its type.
