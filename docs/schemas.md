# Schemas, validation and transformation

> Design note. Implemented, with the deviations listed at the end.

> The type is the schema. Data enters typed code through one door, `as`,
> and the checker knows what came through.

Zod, Pydantic and io-ts exist because their host languages erase types at
runtime, so a program that receives JSON has to describe the expected shape
a second time as a value. Monty does not have that split. Its types are
already what a schema describes, and `ask` already turns a record type into
a provider schema (DESIGN.md, "Schema-directed model output"). This note
finishes the job. It adds constraints, literal choices, defaults and
required fields to types, one conversion operator that validates, a report
form for programs that branch on validity, and two ways to transform records
without repeating their shape.

```monty
type Currency = "USD" or "AUD" or "EUR"

type LineItem = {
  description: str,
  quantity: num where it >= 1,
  total: num where it >= 0,
}

type Receipt = {
  vendor: str,
  currency: Currency = "AUD",
  total: num where it >= 0,
  tax: num?,
  items: list[LineItem],
}

let receipt: Receipt = photo.ask("Read the final charged amounts.")
let paid = receipt.total + (receipt.tax ?? 0)

let raw = json("exports/receipt.json")
let again = raw as Receipt

let receipt, issues = raw as Receipt
for issue in issues { print(issue.path, issue.message) }

let stamped = {...receipt, seen: 3s}
type Summary = Receipt & {seen: dur}
```

## Types carry the rules

A `type` declaration names a type. It is an alias, so two records with the
same fields are the same type whatever they are called, as today.

Four additions turn a type into a schema.

1. Literal choices. `"USD" or "AUD" or "EUR"` is a type with three values.
   `or` between literals in type position, and the checker treats the
   result as a `str` that `match` can exhaust. Numbers and bools work the
   same way.
2. Constraints. `num where it >= 0` narrows a type with a boolean
   expression. `it` names the value. A constraint may read other fields of
   the same record, so a clip record may declare its `end` as `dur where
   it > start`. Constraints are ordinary monty expressions over `num`, `str`,
   `bool`, `dur` and lists, with no model calls and no effects.
3. Defaults. `currency: Currency = "AUD"` fills an absent field on the way
   in. A field with a default is never `missing` inside typed code.
4. Required and optional. `tax: num?` may be absent and becomes `missing`.
   Every other field is required. A required field that is absent or fails
   its constraint is a validation failure, which closes the gap
   `docs/errors.md` names, where `ask` today marks every field optional
   (`monty/check.py:836`).

A constraint is part of the type, so `fn pay(total: num where it >= 0)`
is a precondition and the checker enforces it at every call with a literal
argument and at every `as`. Between typed values no check runs, because a
value of the type already passed it. This is Ada's subtype and Liquid
Haskell's refinement type, with the checks at the boundary instead of in a
solver.

## One door in

Untyped data has the type `Json`. `json(path)` and `json_text(str)`
produce it, as will any future reader of CSV, YAML or a provider's raw
reply. A `Json` value has no fields and no methods. The only thing a program
can do with it is convert it.

```monty
let receipt = raw as Receipt
```

`value as T` validates `value` against `T` and returns a `T`. A failure
stops the cell, as every failure does (`docs/errors.md`), and the message
lists every issue with its path.

```text
error (line 9): raw is not a Receipt
  items[2].total: -4 fails total >= 0
  vendor: missing
  currency: "GBP" is not "USD", "AUD" or "EUR"
```

`value as? T` returns `T?`. It is `missing` when validation fails, for the
program that only needs to know whether the data fits.

A two-name `let` binds the issues instead of raising them.

```monty
let receipt, issues = raw as Receipt
```

`receipt` is a `T?` and `issues` is `{path: str, message: str}[]`. Taking
the issues is what makes a failure non-fatal, so the strict and lenient
forms are one operator and the difference is visible in the binding. It
is the form for a program that reports, repairs or counts, and the
language still gains no `Result`.

`as` also converts between typed values. `receipt as Summary` checks the
extra constraints of `Summary` and nothing else, because the shared fields
already hold. `x as num` on a `str` parses the number and fails on
anything else. No conversion is silent. This is Alexis King's "parse, don't
validate". A validated value has a different type from an unvalidated one,
so a later function cannot receive data that nobody checked.

## Schemas drive models

`ask` and the contextual `extract` in DESIGN.md send a type to a provider
as a schema. Constraints travel too. A literal choice becomes an enum, a
`where` on a number becomes a minimum or a maximum when it has that shape,
and a default tells the provider the field is optional. Providers that
support constrained decoding use the schema to shape generation. Providers
that do not get the schema in the prompt and the reply goes through `as`
like any other untyped data. Either way only a valid `Receipt` enters the
program, and a failure is reported with the same issue list.

A constraint the provider cannot express still runs at the boundary. The
schema a provider sees is a projection of the type, and the type stays the
authority.

## Transformation

Two operations cover most reshaping without a second shape declaration.

Record update. `{...receipt, seen: 3s}` copies a record with a field added
or replaced. The result type is the record's type with that field's type.
`{...receipt, total: "x"}` is a type error.

Type composition. `Receipt & {seen: dur}` is the record type with the extra
field, and `Receipt & {total: num where it <= 1000}` is the same record with
a tighter constraint. `&` is CUE's unification. Two constraints on one
field both apply, and two incompatible types on one field are a type error.
A value of `Receipt & X` is a `Receipt`, so functions that take a `Receipt`
accept it.

Field selection from a type, as in TypeScript's `Pick`, waits. A record
literal that copies the two fields is short enough, and destructuring
`let {vendor, total} = receipt` from `docs/patterns.md` is shorter.

Transformations on the way in, zod's `transform` and Pydantic's
validators, are ordinary functions.

```monty
fn normalise(r: RawReceipt) -> Receipt { ... }
let receipt = normalise(raw as RawReceipt)
```

This is explicit, typed at both ends and testable. A transform hidden in a type makes the
type lie about what the data looked like.

## Rules

1. A type SHOULD be the only schema. No schema objects, no string schema
   language. The record-of-strings form of `ask` becomes `ask` with a type
   and the string form goes away.
2. Untyped data SHOULD enter through `as`, `as?` or `validate` and nowhere
   else. `Json` has no other operations.
3. A validation failure SHOULD report every issue with its path, not the
   first one.
4. Conversion SHOULD NOT coerce silently. A string in a number field fails.
   `_coerce_record` (`monty/media.py:49-64`) goes away with the string
   schema language.
5. Constraints SHOULD be pure. No model calls, no file reads, no effects in
   a `where`.
6. Transforms SHOULD be functions. A type describes a shape, it does not run
   code.
7. Provenance SHOULD record each conversion, which type, from which source,
   with which issues, so the DESIGN.md wish for `receipt.total.source`
   has a place to live.

Against the DESIGN.md decision checklist, schemas are a general property of
media programs because every model reply and every file is untyped data,
the checker must know them to drive extraction and to refuse unchecked data,
and a library cannot stop a `Json` value from flowing into typed code. The
`Json` type and `as` are what make the guarantee a language guarantee.

## Proposed implementation

- `monty/lexer.py`. `type`, `as`, `where`, `it` and `json` are not
  keywords today. `type`, `as` and `where` become keywords. `it` stays a
  name that the checker binds inside a `where`. `...` joins the token set.
- `monty/ast.py`. `TypeDecl(name, type)`, `As(expr, type, optional)`,
  `Spread` inside `RecordLit`. Type expressions gain `Literal`, `Union`,
  `Where(base, expr)`, `Default(type, expr)` and `And(left, right)`.
- `monty/parser.py`. `type` statements, `type_expr` extended with literals,
  `or`, `where`, `=` defaults in record fields and `&`. `as` and `as?` at
  postfix precedence. `...expr` in record literals. `TYPE_NAMES` becomes a
  scope of declared names.
- `monty/types.py`. `LitT(value)`, `UnionT(members)`, `RefinedT(base,
  predicate)`, `JSON`, record fields gain `default` and `required`.
  `assignable` treats `RefinedT(base)` as assignable to `base`, and
  `UnionT` of literals as assignable to its base primitive. `&` unifies
  two `RecordT`s.
- `monty/check.py`. Type declarations in the module scope. `As` checks the
  target is a declared or structural type and yields it, or `OptT` for
  `as?`. `where` expressions are checked with `it` bound to the base type
  and sibling fields in scope. Literal arguments to refined parameters are
  evaluated at check time. `ask` with a type argument replaces the string
  schema and contextual inference follows DESIGN.md.
- `monty/validate.py` (new). `convert(value, type) -> (value, issues)` walks
  the type, applies defaults, checks constraints with the interpreter, and
  collects `Issue` records with JSON-pointer paths. `as` raises a
  `MontyError` built from the issues, `as?` returns `MISSING`, `validate`
  returns the record.
- `monty/interp.py`. `json` and `json_text` builtins return a `Json`
  wrapper over Python data. `As` calls `convert`. Record spread copies.
- `monty/media.py` and `monty/providers/`. `schema_for(type)` builds JSON
  Schema with `enum`, `minimum`, `maximum`, `required` and `default`.
  Replies pass through `convert`. `_coerce_record` is deleted.
- `monty/runtime.py`. A conversion event beside the model events, so the
  provenance chips show "as Receipt, 0 issues".
- `monty/format.py`, `monty/cells.py`, `monty/lsp.py`, the grammar. New
  nodes, `type` in cell definitions, hover on a type name showing its
  fields and constraints.
- Tests. `tests/test_schema.py` (new) covers literal unions, constraints
  including sibling fields, defaults, required and optional, `as` failure
  messages with paths, `as?`, `validate`, spread, `&` unification and the
  provider schema projection. `tests/test_check.py` covers type
  declarations, refined parameters with literal arguments, `Json` having no
  operations, and `&` conflicts. `tests/test_media.py` moves the `ask`
  tests to typed schemas.
- `examples/receipts.monty`. A `type Receipt` with a constraint and a
  default, and `as` on a saved JSON export.

## Sources

- [Zod](https://zod.dev/). Schema objects with `parse`, `safeParse`,
  `refine`, `default` and `transform`, the ergonomics this note aims at
  without the second declaration.
- [Pydantic](https://docs.pydantic.dev/latest/). Types as validators, strict
  and lax modes, and error lists with locations.
- Gcanti, [io-ts](https://github.com/gcanti/io-ts). Runtime types that
  derive a static type, the closest prior design to "the type is the
  schema".
- TypeScript handbook,
  [literal types](https://www.typescriptlang.org/docs/handbook/2/everyday-types.html#literal-types)
  and [utility types](https://www.typescriptlang.org/docs/handbook/utility-types.html).
  Literal unions and the `Pick` family this note defers.
- CUE, [The logic of CUE](https://cuelang.org/docs/concept/the-logic-of-cue/).
  Types and values in one lattice, constraints as types, and `&` as
  unification.
- Czaplicki, Elm guide, [JSON](https://guide.elm-lang.org/effects/json.html).
  Decoders as the one door from untyped data into typed code.
- King,
  [Parse, don't validate](https://lexi-lambda.github.io/blog/2019/11/05/parse-don-t-validate/)
  (2019). Why a validated value needs a different type from an unvalidated
  one.
- Vazou, Seidel, Jhala, Vytiniotis and Peyton Jones,
  [Refinement Types for Haskell](https://doi.org/10.1145/2628136.2628161)
  (ICFP 2014), and [Liquid Haskell](https://ucsd-progsys.github.io/liquidhaskell/).
  `where` as a refinement, checked at the boundary here rather than proved.
- AdaCore,
  [Introduction to Ada, strongly typed language](https://learn.adacore.com/courses/intro-to-ada/chapters/strongly_typed_language.html).
  Subtypes with range constraints checked at conversion.
- Findler and Felleisen,
  [Contracts for Higher-Order Functions](https://doi.org/10.1145/581478.581484)
  (ICFP 2002), and Racket,
  [Contracts](https://docs.racket-lang.org/guide/contracts.html). Boundary
  checks that name the party at fault.
- Meyer, Eiffel,
  [Design by Contract](https://www.eiffel.com/values/design-by-contract/introduction/).
  Preconditions on parameters.
- [JSON Schema](https://json-schema.org/). The projection providers receive.
- Willard and Louf,
  [Efficient Guided Generation for Large Language Models](https://arxiv.org/abs/2307.09702)
  (2023), and OpenAI,
  [Structured Outputs](https://platform.openai.com/docs/guides/structured-outputs).
  Constrained decoding from a schema.
- Clojure, [spec Guide](https://clojure.org/guides/spec), and Metosin,
  [malli](https://github.com/metosin/malli). Specs as data with
  explanations, the model for `validate` returning a record.
- Rust, [Serde](https://serde.rs/). Marshalling derived from the type.

## Implementation notes

The note is implemented with these deviations.

1. Lists are written `T[]`, not `list[T]`. The legacy spelling still
   parses and `monty fmt` rewrites it.
2. Record fields print in name order. `RecordT` is structural and sorted,
   so the formatter's canonical order is alphabetical.
3. `ask` keeps its string-schema form beside the typed form
   `img.ask(Receipt)`. Removing the record-of-strings form (rule 1) waits
   until the examples migrate.
4. A `where` predicate may read `it`, sibling fields at the same record
   level, and the pure builtins, and nothing else. Nested refinements
   (inside a list element, say) see only `it`.
5. `x as num` parses a string at the top level only. A string in a number
   field still fails, which is what rule 4 requires.
6. A `dur` field accepts a JSON number as seconds, because JSON has no
   duration syntax.
7. Real exports are mixed, so a list type converts row by row when the
   issues are bound. `let orders, bad = raw as Order[]` splits a list
   into the rows that fit, converted and in order, and the issues of
   the rows that do not, with `[row]` paths, while
   `let orders = raw as Order[]` raises on the first bad row. A
   two-name `let` is only legal on an `as`, which keeps tuples out of
   the language. `raw @ Order[]` is the sugar for the good half alone,
   the same collapse-to-a-decision gesture as `regions @ 0.9`. `Json[]`
   also remains a conversion target for splitting without trusting any
   row.
10. `validate(value, T)` is gone. A two-name `let` on any type does the
    same work with one operator instead of a builtin, and the binding
    makes the strict-or-lenient choice visible at the call site. The
    dependency the note could not express, that an empty issue list
    implies a present value, is now checked by the program:
    `if receipt == missing` narrows.
11. A conversion failure reads `raw does not fit Receipt`, not "is not
    a Receipt", because an article in front of a type name is wrong as
    often as it is right (`a R[]`).
8. A field with both `?` and a default is a parse error; a default
   already means the field is never missing.
9. `str in ["USD", "AUD", ...]` is sugar for a literal union, for the
   long lists where an `or` chain stops reading. Both spellings build
   the same type; the canonical presentation uses `or` up to three
   members and `in [...]` beyond.
