# The Mentat

> Design note. Not implemented.

> A compiler already knows the answer to almost every question worth
> asking about a program. It throws nearly all of it away and prints a
> sentence.

## The asymmetry this is built on

Asking a compiler a question costs a human about thirty seconds: form the
question, find the incantation, read the output, come back. That is dear
enough that people ask two or three times a day and otherwise guess.
Language tooling has been designed around that price ever since — a
handful of queries, each wrapped in enough ceremony to be worth the trip.

For a program writing a program, a query costs microseconds and a few
hundred tokens. It can ask forty questions before writing a line, and the
answers are cheaper than the mistakes they prevent.

So there is a whole class of features whose value is *high information
per query* and whose cost is *friction per query*, and every one of them
has been systematically under-built, because the friction was the binding
constraint and no longer is.

| | Human | A program writing a program |
|---|---|---|
| Cost of one query | ~30 seconds, context switch | microseconds, a few hundred tokens |
| Queries before writing a line | 0–2 | 40 if it helps |
| Tolerance for structured output | low, wants a sentence | high, wants a derivation |
| Memory of the API between sessions | good | none |
| Willingness to check a hunch | low | total |

The Mentat is the interface that assumes the second column.

## Four things that are one thing

The features that prompted this note look separate and are not:

| Looks like | Is really | The question |
|---|---|---|
| Typed holes | a query about a **position** | *what belongs here?* |
| Content-addressed definitions | a query about **identity** | *what is this, exactly, and what depends on it?* |
| Taint and provenance | a query about **flow** | *where did this come from, where can it reach?* |
| "Compiler as oracle" | the **interface** to all of them | *ask me* |

Underneath is one claim: **a program is a queryable knowledge base, not a
text file that gets translated.** The checker already builds that
knowledge base — every type at every position, every binding, every
dependency, every conversion boundary — and then discards it, keeping a
list of complaints.

## The name

`Mentat`. In Herbert's *Dune*, Mentats are humans trained as analytical
engines after thinking machines are outlawed: they hold the data, and
their entire function is to be *asked*. That is exactly the relationship
wanted here, and it is a better metaphor than "oracle", which implies
mystery and a single cryptic answer rather than a patient interlocutor
you can interrogate forty times.

Runners up, and where each is better used:

| Candidate | Why not the umbrella | Where it fits |
|---|---|---|
| Truthsayer | too narrow: detects lies, does not explain | the **verification** query family — *has this been checked?* |
| Other Memory | too narrow: ancestral recall only | the **provenance** query family — *where did this come from?* |
| Guild Navigator | folds space, sees paths | evocative but obscure; path search is a query, not the system |
| Kwisatz Haderach | sees all futures at once | overclaims; also insufferable |
| Oracle | mysterious, one-shot, Delphic | what we are moving away from |

So: the system is the **Mentat**, and two of its query families keep the
names that suit them, **Other Memory** and **Truthsayer**. Everything
else is spelled plainly, because a design note is not a costume party.

## What can be asked

### Position — *what belongs here?*

A hole is written `?` and is a legal expression anywhere. The program does
not run with one in it, but it checks, and the Mentat can be asked what
would fill it.

```monty
fn owed(o: Order) -> num {
  return o.total + ?
}
```

| Query | Answer |
|---|---|
| `type-at` | the type the hole must have, fully resolved |
| `fits` | every in-scope binding, field and function whose result type fits, ranked by distance |
| `path` | **how to get from what I have to what I want**: given `Json` in scope and `Order[]` wanted, the answer is `as Order[]` |
| `complete` | for a partial call `f(a, ?, c)`, the type and candidates for the gap |

`path` is the one no human would use often enough to justify building.
Given a set of values in scope and a target type, search the graph of
in-scope functions for a composition that gets there. Hoogle answers this
for a whole ecosystem by type signature; the Mentat answers it for *this
scope*, which is a far smaller and far more useful search.

### Identity — *what is this, exactly?*

Every definition has a hash of its meaning: the formatter's canonical
rendering with comments and names normalised, plus the hashes of what it
depends on. `docs/identity.md` already specifies this for notebook cells;
this is the same rule applied to definitions.

| Query | Answer |
|---|---|
| `hash` | the definition's identity, stable across renaming and reformatting |
| `dependents` | exactly what breaks if this changes — not a text search |
| `changed-since` | between two states, which definitions changed *meaning* rather than spelling |
| `impact` | **before making an edit**: given a proposed new signature, every call site that would stop checking, with its error |
| `seen-before` | has this exact definition existed before, under any name? |

`seen-before` is aimed squarely at a failure mode humans do not have. A
model rewrites the same list helper for the fortieth time because it
cannot remember writing it. A content-addressed store answers instantly:
*this is `std.chunks`, it already exists, it already has tests*. The
antidote to no long-term memory is a codebase that has one.

`impact` inverts the edit loop. Today the sequence is edit, check, read
errors, undo. With the knowledge base available it is ask, read the
consequences, then decide — which is what a careful engineer does anyway
and what a model cannot currently do at all.

### Other Memory — *where did this come from?*

Every value carries its ancestry. Monty already does this for media:
a region knows which detector produced it and with what evidence.
Generalised, it answers the question that makes generated code
frightening.

| Query | Answer |
|---|---|
| `origin` | the chain behind a value: this num came from `sqlite.query`, which came from a file read |
| `reaches` | forward flow: if a model's output is put here, which effects can it touch? |
| `flows-into` | every sink a given source can reach, statically |

### Truthsayer — *can this be trusted?*

This is taint analysis, and monty already has most of it without having
called it that. **`as` is a sanitisation boundary.** `Json` is untrusted
data with no operations; the only way out is a conversion that applies
constraints. That is precisely the shape of an information-flow lattice,
built for a different reason.

| Query | Answer |
|---|---|
| `verified` | has this value passed a conversion, a constraint, or a property? |
| `unchecked` | every value reaching an effect without passing a boundary |
| `coverage` | per definition: which tests, properties and constraints touch it |
| `weakest` | **the least-verified definition in the program** — where effort pays best |

`weakest` is the query that changes behaviour. A model asked to "improve
the tests" will spray them uniformly. A model told *"`migrate` is the
least-verified thing you wrote, and it is reachable from a write"* does
the right work.

### Consequence — *what happens if?*

| Query | Answer |
|---|---|
| `effects` | the effect set of a call: what it reads, writes, spends |
| `cost` | model calls, estimated tokens, IO, derived from the effect set |
| `equivalent` | did this edit change behaviour, or only spelling? |
| `shrink` | given a failure, the smallest program that still fails — not the smallest input, the smallest **program** |
| `ambiguous` | expressions with more than one plausible reading under weaker typing: where the author probably meant something else |

`shrink` is delta debugging pointed at source rather than data. When a
model is handed a 200-line failure it will guess; handed a six-line one
it will usually see it.

### Repair — *fix it*

| Query | Answer |
|---|---|
| `fixes` | for each diagnostic, concrete edits, not prose advice |
| `apply` | apply them and re-check, iterating until stable or stuck |
| `why` | **the derivation**: the chain of inference that produced this type error |

`why` is the query that is actively worse for humans. Nobody wants a
constraint-solving trace. A model wants exactly that, because it needs to
know *which assumption to abandon*, and a sentence does not say.

### Self-description — *what exists?*

| Query | Answer |
|---|---|
| `surface` | every callable name with its type, as structured data |
| `examples` | usage drawn from the codebase's own tests |
| `budget` | any answer, elided by relevance to fit *n* tokens |

`budget` is the protocol feature with no human analogue: *"answer this in
under two thousand tokens."* An answer that does not fit its consumer is
not an answer, and the Mentat is better placed to decide what to drop
than the caller is.

## The protocol

Not a REPL and not the language server. One request, one response, JSON,
over stdio.

```json
{"ask": "fits", "at": "owed/body/2", "budget": 800}
{"ask": "impact", "of": "Order", "change": "{total: num where it >= 100}"}
{"ask": "weakest", "reachable-from": "effects.write"}
```

Four properties matter more than the query list:

1. **Addressed by name and hash, never by position.** Line and column
   arithmetic is the thing a model is worst at, and the thing every
   existing tooling protocol is built on. `owed/body/2` is a path through
   a definition, not a cursor.
2. **Never runs user code.** The same wall `check` and `load` already
   have. A query that needs evaluation says so and is refused unless the
   caller opts in, bounded by the effect set.
3. **Incremental and warm.** A query costs a lookup, not a rebuild.
   Content-addressing is what makes this true rather than aspirational.
4. **Cacheable by the caller.** Answers are keyed by the hashes they
   depend on, so a caller can memoise and know when it is stale.

## Why this is not the language server

The Language Server Protocol carries much of the same data and is the
wrong shape for this consumer:

| | LSP | Mentat |
|---|---|---|
| Addressing | line and column | name and content hash |
| Audience | a human's editor | a program |
| Query set | hover, completion, definition | plus path search, impact, provenance, shrink, derivation |
| Response size | whatever it is | budgeted |
| Framing | *show me* | *tell me, and show your working* |

The Mentat could be served *by* the same analysis. It is a second face on
the same knowledge base, aimed at a different reader.

## Rules

1. The Mentat SHOULD answer from the checker's own knowledge. A query
   that needs a separate analysis engine is a query whose answer the
   compiler should have kept in the first place.
2. A query SHOULD NOT run user code. Static by default; evaluation is a
   separate, opted-into, effect-bounded class.
3. Every answer SHOULD be addressed by name or hash. Positions are an
   output format, never an input.
4. Every answer SHOULD be budgetable. The caller states what it can
   afford; the Mentat decides what to drop.
5. An answer SHOULD carry the hashes it depends on, so a caller can cache
   it and know when it is stale.
6. A hole SHOULD check but never run. `?` is a legal expression with an
   inferred type and no value.
7. The Mentat SHOULD NOT be a second implementation of the checker. If
   answering a query requires reimplementing inference, the checker needs
   to expose more, not the Mentat to know more.

## What monty already has

More than is comfortable to admit, given none of it was built for this.

| Piece | Where it already is |
|---|---|
| A type at every position | `Occ` records, already feeding hover |
| The full API surface | `Checker.module` and `type_defs` |
| Content-addressed identity | `docs/identity.md`, specified for cells |
| Canonical rendering for hashing | `monty fmt` — one true format, no style noise |
| A sanitisation boundary | `as`, `as?`, and the two-name `let` |
| Provenance | media values, which name their model and evidence |
| Constraints as machine-checkable facts | `where` on types and parameters |
| Errors with a suggested repair | `hint`, in prose — one step from structured |
| Determinism | seeded distributions, so an answer is reproducible |

The gap is smaller than the ambition suggests. Most of this note is about
*keeping and exposing* what the checker computes and currently throws
away.

## What it would cost, and what it changes

Two costs are real. Content-addressing definitions is a change to how a
codebase is stored, and everything else here leans on it — `dependents`,
`impact`, `equivalent`, `seen-before` and cheap incrementality are all
consequences of identity being a hash rather than a filename and a line.
And a query interface is a public surface: once a model depends on
`fits`, its shape is hard to change.

The interesting consequence is not the cost but the inversion. If asking
is free, a language no longer has to be small enough to *remember*. Human
languages keep their core vocabulary tight because a person must hold it
in their head; that constraint is why the good name is taken and the
precise one does not exist. A language whose vocabulary is discoverable by
query can afford to be far larger and far more precise — five hundred
exact primitives instead of fifty overloaded ones — because nobody has to
memorise it.

The same inversion applies to types. The usual argument against strong
annotation is the burden of writing it. If `fits` and `type-at` answer
that burden on demand, the argument weakens, and the language can ask for
more precision than would be reasonable to demand of a person.

Which is the general shape of the thing: **the Mentat is not a
convenience layer over a language designed for people. It is what lets a
language stop being designed for people's memory.**

## Sources

- Herbert, *Dune* (1965). Mentats, Truthsayers and Other Memory. The
  Mentat is the one who is asked.
- Unison, [The big idea](https://www.unison-lang.org/docs/the-big-idea/).
  Definitions identified by a hash of their content, and everything that
  follows: renaming is free, dependencies are exact, and "what depends on
  this" is a lookup rather than a search.
- Omar et al.,
  [Hazelnut: A Bidirectionally Typed Structure Editor Calculus](https://hazel.org/papers/hazelnut-popl17.pdf)
  (POPL 2017), and Agda's and Idris's interactive holes. A program with a
  gap is still a program with a type.
- Mitchell, [Hoogle](https://hoogle.haskell.org/). Search by type rather
  than by name — the ancestor of `fits` and `path`.
- Meta, [Glean](https://glean.software/), and GitHub,
  [CodeQL](https://codeql.github.com/). Source code as a database you
  query, rather than text you grep.
- Denning, [A Lattice Model of Secure Information Flow](https://doi.org/10.1145/360051.360056)
  (CACM, 1976), and Perl's taint mode. Untrusted data, sanitisation
  boundaries, and the sinks they protect — which `as` already is.
- Zeller and Hildebrandt,
  [Simplifying and Isolating Failure-Inducing Input](https://doi.org/10.1109/32.988498)
  (IEEE TSE, 2002). Delta debugging, pointed here at programs rather than
  inputs.
- The Rust Project,
  [JSON diagnostics and `cargo fix`](https://doc.rust-lang.org/rustc/json.html).
  Diagnostics as structured data carrying machine-applicable edits, which
  is the shape `hint` should grow into.
- Microsoft, [Language Server Protocol](https://microsoft.github.io/language-server-protocol/).
  The same knowledge base, addressed for a human's editor — worth reading
  for what it assumes about its reader.
- Goldberg and Robson, *Smalltalk-80: The Language and its
  Implementation* (1983). The image: a live system you interrogate rather
  than a text you compile.
