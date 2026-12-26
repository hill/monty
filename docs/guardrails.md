# Guardrails

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Partly implemented.

> When a mistake matters, give the fact a syntax the checker understands
> and refuse the program. A rule a model cannot break beats a convention it
> is asked to follow.

Language models write most new monty code, and models fail in patterns.
They invent APIs, treat guesses as facts, swallow errors, leave dead code,
let comments rot and depend on the machine they ran on. Each pattern is an
opportunity, because a language can make a mistake inexpressible rather
than merely discouraged. This note collects the guardrails monty has, the
ones other notes propose, and the lint rules that close the remaining gaps.

## The table

| Failure | Guardrail | Status |
|---|---|---|
| Invents an API | Closed builtin set, unknown names and unknown named arguments are type errors, no dynamic attribute access | Implemented |
| Treats a guess as a fact | Branching on `Dist` or evidence needs `@` or `p()` | Implemented |
| Coerces data quietly | `Json` enters through `as` only, no implicit conversion | `docs/schemas.md` |
| Swallows an error | No `try`, the cell is the boundary | Implemented, `docs/errors.md` |
| Leaves stale docs | `[refs]` must resolve, examples must run | `docs/comments.md` |
| Leaves dead code | Unused definitions are lint errors | Proposed below |
| Comments out code | No block comments | `docs/comments.md` |
| Shadows a builtin | Shadowing a builtin is a lint error | Proposed below |
| Depends on the machine | Seed and sample count in the source, models in a lockfile | Proposed below |
| Trips on grammar ambiguity | A newline ends a postfix chain | Implemented |
| Loops over a model call blindly | Effect metadata and `monty plan` | Future, `docs/notebook.md` |
| Mutates another cell's state | Notebook lint rejects cross-cell mutation | Implemented |
| Writes in a house style of its own | One formatter, no options | Implemented |

The rest of this note specifies the four proposed rows.

## Unused code is an error

A model that loses the thread leaves bindings nothing reads and functions
nothing calls. Humans skim past them, and the next model treats them as
load-bearing. Go made unused imports and locals compile errors and its
ecosystem has no dead-import problem.

The rule. A top-level `let`, `fn` or `type` that nothing references, in its
file or through `use`, is a lint error. A local `let` or parameter that
nothing reads is a lint error. A name starting with `_` opts out, which is
the escape for work in progress. In a notebook, a definition used by no
cell is the same error, and the cell graph already knows
(`monty/cells.py`, `CellAnalysis.references`). Unreachable `match` arms are
the same idea and already belong to `docs/patterns.md`.

## Shadowing a builtin is an error

`let p = uniform(0, 1)` followed by `p(flip)` fails today with "Dist[num]
is not callable", because the binding silently shadowed the probability
builtin. The program that provoked this note did exactly that. A model
picks short statistical names, and monty's builtins are short statistical
names, so the collision is not rare. Elm makes every shadowing a compile
error and its error message explains the rename. Monty needs it only for
builtins, where the confusion is between a value and the language.

The rule. Binding a name in `BUILTINS`, as a `let`, a parameter, a loop
variable or an import, is a lint error naming the builtin.

## The program states its randomness

Results must not depend on the shell. `seed(7)` is already in the language.
The sample count is not, it came from `MONTY_SAMPLES` in the environment,
which was expedient and wrong. The count changes every probability the
program prints, so it is part of the program.

The rule. `samples(20000)` is a top-level statement, legal before the first
expression that builds a distribution and an error after, because lifted
operations pair samples by index and one program gets one count
(`monty/dist.py`, `N_SAMPLES`). The notebook accepts it once per document.
Provenance records both count and seed beside the model that produced a
result, and `MONTY_SAMPLES` remains as a CI override only. Model versions
belong in a lockfile the same way, which is the `monty.lock` piece of
`docs/proposals/identity.md` future work.

## The grammar has no traps

A model completes lines, so any place where a newline changes meaning
silently is a trap. Monty has one today. Postfix parsing continues across
newlines, so

```monty
let x = 3
[one, two]
```

parses as `3[one, two]` and fails with "expected ']'", far from the cause.
JavaScript's semicolon insertion has the same hazard with lines that open
on `[` or `(`, and style guides ban the pattern rather than fix it.

The rule, now in the parser's postfix loop. A postfix `(` or `[` must
start on the same line as the expression it extends, using the token line
numbers the lexer already carries. A call or index may still span lines
once opened. `.` stays free, a line cannot start with a member access, so
it carries no ambiguity. This is Swift's rule for postfix `(`, and it
removed the trap instead of documenting it.

## What stays out of reach

A checker cannot prove a summary line true, cannot know that `near` is the
relation the author meant, and cannot stop a model from writing a correct
program that answers the wrong question. The design response is the same
everywhere, keep unprovable prose short, keep every provable claim in
syntax, and keep results reproducible so a wrong answer at least repeats.

Against the DESIGN.md decision checklist, every rule here is enforced by
the checker or the linter, which is the definition of belonging to the
language.

## Proposed implementation

- `monty/check.py`. Track reads per binding, report unused definitions and
  parameters after a program checks, with `_` exempt. Refuse `let`, params,
  loop variables and imports whose name is in `BUILTINS`. A `samples`
  builtin typed `(num) -> nil`, with a checker pass that rejects it after
  the first distribution-building expression.
- `monty/dist.py`. `set_samples(n)` guarded by "no distribution exists
  yet", recorded for provenance.
- `monty/parser.py`. The postfix loop stops when the next token's line
  differs from the previous token's and the operator opens a chain.
- `monty/cli.py` and `monty/lsp.py`. The new diagnostics flow through
  `monty lint` and the LSP unchanged, they are ordinary `Diag`s.
- `monty/notebook.py`. `samples` accepted in the first code cell only, and
  count plus seed added to the payload provenance.
- Tests. Unused and `_`-exempt cases, each shadowing site, `samples` before
  and after a distribution, the newline rule for `[`, `(` and `.` with a
  spanning call still allowed, and formatter round trips.

## Sources

- Go FAQ,
  [unused imports and variables](https://go.dev/doc/faq#unused_variables_and_imports).
  Dead code as a compile error, and why the escape hatch is an edit, not a
  flag.
- Elm compiler hints,
  [shadowing](https://github.com/elm/compiler/blob/master/hints/shadowing.md).
  Shadowing as an error with a rename suggestion.
- MDN,
  [automatic semicolon insertion](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Lexical_grammar#automatic_semicolon_insertion).
  The newline trap this note removes.
- The Go Blog, [gofmt's style is no one's favourite](https://go.dev/blog/gofmt).
  One format ends the argument.
- Cargo book,
  [Cargo.toml versus Cargo.lock](https://doc.rust-lang.org/cargo/guide/cargo-toml-vs-cargo-lock.html).
  The lockfile split monty.lock copies for model weights.
- Spracklen, Wijewickrama, Sakib, Maiti, Viswanath and Jadliwala,
  [We Have a Package for You!](https://arxiv.org/abs/2406.10279) (2024), on
  package hallucination by code-generating models. Measured API and package invention by models.
- Perry, Srivastava, Kumar and Boneh,
  [Do Users Write More Insecure Code with AI Assistants?](https://arxiv.org/abs/2211.03622)
  (2022). Model-written code fails in patterns worth designing against.
