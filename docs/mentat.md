# The Mentat

The Mentat is Monty's static analysis service for programs which write
Monty programs.

It answers structured questions about typed holes, definitions, dependencies,
proposed edits, and checked source changes. It never runs Monty code.

The current protocol version is `monty-mentat/1`.

## Start the service

Run the service at a Monty project root.

```sh
monty mentat .
```

The service reads one JSON object per line from standard input. It writes one
JSON object per line to standard output.

```json
{"ask":"surface","path":"main.mt"}
{"ask":"holes","path":"main.mt"}
```

The process stays warm between requests. End standard input to stop it.

Use `monty ask` for one request without a long-running process.

```sh
monty ask '{"ask":"surface","path":"main.mt"}' .
```

The final argument is the project root. It defaults to the current directory.

## Typed holes

A typed hole is an expression written as `?`.

```monty
type Order = {
  tax: num,
  total: num,
}

fn owed(order: Order) -> num {
  return order.total + ?
}
```

The checker analyses the program around the gap. This hole requires a `num`.

The Mentat can inspect incomplete source. `monty run`, `monty test`, and
`monty lint` refuse a program which still contains a hole.

A hole can appear wherever an expression can appear. Expected types flow from
these contexts.

- Function returns.
- Function arguments.
- Annotated bindings.
- List and tuple elements.
- Record fields.
- Match arms.
- Conditional branches.
- Assignments and operators.

## Stable addresses

Mentat requests address syntax through an AST path.

```text
owed/body/0/value/right
```

This path means the right operand inside the first return statement in
`owed`.

Addresses avoid line and column input. Responses may include locations for
display.

Ask `holes` again after a structural edit. An inserted statement can change
an address within the edited definition.

## Request shape

Every request contains an `ask` field.

```json
{
  "ask": "fits",
  "path": "orders.mt",
  "at": "owed/body/0/value/right",
  "budget": 2000
}
```

Common request fields follow.

| Field | Type | Meaning |
|---|---|---|
| `ask` | string | Query name |
| `path` | string | Source path below the project root |
| `source` | string | Optional in-memory replacement for `path` |
| `at` | string | Typed-hole address |
| `budget` | integer | Preferred maximum response size in bytes |

The `source` field lets an agent inspect an edit before writing it. The service
does not change files.

Paths cannot leave the project root.

## Response shape

Every response contains these fields.

```json
{
  "protocol": "monty-mentat/1",
  "ok": true,
  "ask": "type-at",
  "complete": true
}
```

`complete` becomes `false` when a budget removes ranked results. Required
identity and status fields remain.

Source-based responses contain the source hash used for analysis.

```json
{
  "source": {
    "path": "orders.mt",
    "hash": "454c29bd80aeff22cfb011293aa817c85ad452cdf52d74fdd7be27b4c3e931c4"
  }
}
```

Callers can cache an answer against this hash. A changed hash makes the answer
stale.

## Discover the protocol

The `describe` query lists supported queries.

```json
{"ask":"describe"}
```

Each entry states that the query does not run code.

An agent should call `describe` when it meets an unknown protocol version.

## Find typed holes

The `holes` query lists every hole in one source file.

```json
{"ask":"holes","path":"orders.mt"}
```

Example response data follows.

```json
{
  "holes": [
    {
      "address": "owed/body/0/value/right",
      "definition": "owed",
      "inferred": "num",
      "required": "num",
      "location": {"line": 8, "col": 24},
      "type_data": {
        "display": "num",
        "kind": "primitive",
        "name": "num"
      }
    }
  ]
}
```

Use the returned address for `type-at`, `fits`, or `path`.

## Ask for the required type

The `type-at` query returns the required type at one hole.

```json
{
  "ask": "type-at",
  "path": "orders.mt",
  "at": "owed/body/0/value/right"
}
```

The response contains a display string and a structured type tree.

```json
{
  "required": "num",
  "type_data": {
    "display": "num",
    "kind": "primitive",
    "name": "num"
  }
}
```

Structured types cover primitives, opaque types, collections, tuples,
records, functions, optionals, distributions, literals, unions, refinements,
and type variables.

## Find expressions which fit

The `fits` query ranks expressions available at a hole.

```json
{
  "ask": "fits",
  "path": "orders.mt",
  "at": "owed/body/0/value/right"
}
```

Example candidates follow.

```json
{
  "required": "num",
  "candidates": [
    {
      "expression": "order.tax",
      "type": "num",
      "kind": "field",
      "rank": 1,
      "reason": "field of order",
      "edit": {
        "kind": "replace-expression",
        "at": "owed/body/0/value/right",
        "text": "order.tax"
      }
    }
  ]
}
```

The ranking prefers local values, fields, calls without required arguments,
and calls whose arguments already exist in scope.

The returned edit is an AST-addressed replacement. The caller still owns the
file write.

Monty does not yet track effects in function types. A returned call may have
effects, so the caller must inspect that function before applying it.

## Find a type path

The `path` query searches for a short function composition.

```monty
type Order = {total: num}

fn decode(raw: Json) -> Order {
  return raw as Order
}

fn total(order: Order) -> num {
  return order.total
}

fn report(raw: Json) -> num {
  return ?
}
```

Ask for a path to `num`.

```json
{
  "ask": "path",
  "path": "report.mt",
  "at": "report/body/0/value",
  "depth": 3
}
```

The first result is `total(decode(raw))` with two steps.

The current search composes functions with one required argument. It searches
up to three calls by default. `depth` can range from zero through six.

## Inspect the public surface

The `surface` query returns public top-level definitions.

```json
{"ask":"surface","path":"orders.mt"}
```

The query excludes private names which start with `_`.

```json
{
  "definitions": [
    {
      "kind": "type",
      "name": "Order",
      "type": "{tax: num, total: num}",
      "type_data": {
        "display": "Order",
        "kind": "record",
        "name": "Order",
        "fields": []
      }
    },
    {
      "kind": "function",
      "name": "owed",
      "type": "fn(order: Order) -> num",
      "type_data": {
        "display": "fn(order: Order) -> num",
        "kind": "function",
        "parameters": [],
        "returns": {
          "display": "num",
          "kind": "primitive",
          "name": "num"
        }
      }
    }
  ]
}
```

The shortened arrays above show the schema. Real responses contain every
field and parameter.

An agent should ask `surface` before guessing a library name or signature.

## Definition fingerprints

The `hash` query returns four fingerprints for one definition.

```json
{"ask":"hash","path":"orders.mt","of":"owed"}
```

| Hash | Changes when |
|---|---|
| `source` | Exact source for the definition changes |
| `structure` | Normalised checked structure changes |
| `interface` | Public name, kind, or checked type changes |
| `closure` | Structure or a transitive dependency changes |

Structure fingerprints ignore comments, formatting, source locations, and
local binder names.

Interface fingerprints ignore parameter names. Parameter names do not change
function type equality in Monty.

Closure fingerprints group mutually recursive definitions before hashing.
Unrelated definitions do not change an existing closure fingerprint.

These fingerprints describe checked structure. They do not prove arbitrary
behavioural equivalence. For example, `x + 0` and `x` have different
structure fingerprints.

## Find dependants

The `dependents` query reads resolved references rather than text matches.

```json
{
  "ask": "dependents",
  "path": "fees.mt",
  "of": "fee",
  "transitive": true
}
```

The service follows direct references and imported module calls.

```json
{
  "definition": "fee",
  "dependents": [
    "main.mt::invoice",
    "main.mt::report"
  ],
  "sites": [
    {"path": "main.mt", "definition": "invoice"},
    {"path": "main.mt", "definition": "report"}
  ]
}
```

Same-file entries use the definition name alone. Cross-file entries use
`path::definition`.

Set `transitive` to `false` for direct dependants only.

## Compare source snapshots

The `changed-since` query compares two in-memory snapshots.

```json
{
  "ask": "changed-since",
  "before": {
    "path": "fees.mt",
    "source": "fn rate() -> num { return 0.1 }\n"
  },
  "after": {
    "path": "fees.mt",
    "source": "fn rate() -> num { return 0.2 }\n"
  }
}
```

Each changed definition receives one classification.

| Change | Meaning |
|---|---|
| `spelling` | Source changed while checked structure stayed equal |
| `implementation` | Local checked structure changed |
| `interface` | Public name, kind, or checked type changed |
| `dependency` | Only a transitive dependency changed |
| `renamed` | Removed and added definitions share a structure fingerprint |
| `added` | A definition appeared |
| `removed` | A definition disappeared |

Use the CLI when both snapshots are files.

```sh
monty diff before.mt after.mt --json
```

The command exits with zero when no checked definition changed. It exits with
one when the diff contains changes. Read or parse failures exit with two.

Without `--json`, the command prints one short line per definition.

## Predict edit impact

The `impact` query checks a complete in-memory replacement for one file.

```json
{
  "ask": "impact",
  "path": "fees.mt",
  "source": "fn fee(total: str) -> num { return 0 }\n"
}
```

The service compares the replacement with the file on disk. It then rechecks
all Monty files below the project root.

Imported modules read the replacement from memory. The service does not write
the proposed source.

Example response data follows.

```json
{
  "interface_changes": ["fee"],
  "diagnostics": [
    {
      "path": "main.mt",
      "definition": "invoice",
      "line": 4,
      "col": 45,
      "message": "argument type mismatch, wanted str, got num",
      "hint": null
    }
  ]
}
```

The response includes only diagnostics absent from the current project.
Existing failures do not hide new failures.

Project scans ignore hidden directories, `build`, `dist`, `node_modules`, and
`__pycache__`.

## Error responses

A rejected request keeps the process alive.

```json
{
  "protocol": "monty-mentat/1",
  "ok": false,
  "complete": true,
  "error": {
    "code": "unknown-hole",
    "message": "expected one hole at 'owed', found 0",
    "details": {
      "holes": []
    }
  }
}
```

Stable error codes include these values.

- `bad-request`.
- `malformed-json`.
- `unknown-query`.
- `source-read`.
- `bad-source`.
- `parse-error`.
- `unknown-hole`.
- `unknown-definition`.
- `bad-depth`.
- `bad-budget`.
- `outside-root`.
- `analysis-error`.
- `internal-error`.

Set `MONTY_DEBUG=1` during service development. Unexpected host errors then
escape with their Python traceback.

## Response budgets

Set `budget` to a preferred JSON byte count.

```json
{
  "ask": "fits",
  "path": "orders.mt",
  "at": "owed/body/0/value/right",
  "budget": 1200
}
```

The service removes low-ranked collection entries first. It may also remove a
duplicated display path or structured type tree.

Protocol status and identity fields remain. `complete` reports whether the
service removed any data.

The budget is a target. Required fields can make the final response larger.
The minimum accepted budget is 64 bytes.

## MCP use

`monty mcp` serves two separate capabilities.

- `monty_eval` runs code in a stateful session.
- `monty_ask` performs static Mentat queries.

The static tool accepts a request object and a project root.

```json
{
  "request": {
    "ask": "holes",
    "path": "orders.mt"
  },
  "root": "/workspace/project"
}
```

Use `monty_ask` for inspection and edit planning. Use `monty_eval` only when
execution is intentional.

Each MCP project keeps a warm Mentat instance. The analysis cache holds the
128 most recently used source snapshots.

## LLM workflow for filling a hole

An LLM should use this sequence.

1. Write `?` where an expression is missing.
2. Ask `holes` and save the returned source hash.
3. Ask `type-at` if the required type needs inspection.
4. Ask `fits` for local expressions.
5. Ask `path` when `fits` has no suitable result.
6. Apply one returned edit to the same source hash.
7. Ask `holes` again.
8. Run `monty lint` and the relevant tests after no holes remain.

Example requests follow.

```json
{"ask":"holes","path":"orders.mt","budget":800}
{"ask":"fits","path":"orders.mt","at":"owed/body/0/value/right","budget":1600}
```

The agent should discard an edit when the current source hash differs from the
hash attached to its answer.

## LLM workflow for a refactor

An LLM should inspect consequences before writing a public type change.

1. Ask `hash` for the target definition.
2. Ask `dependents` with `transitive` set to `true`.
3. Produce the complete proposed source in memory.
4. Ask `impact` with that source.
5. Update the reported definitions in the same planned edit.
6. Write files only after the impact response has no unexplained diagnostic.
7. Run the full test suite.
8. Run `monty diff` to review the checked change classes.

This sequence gives the agent an exact caller list before mutation.

## LLM workflow for API discovery

An LLM should query types before inventing names.

1. Ask `surface` for the source or package entry file.
2. Match the required input and output types.
3. Insert a typed hole at the intended call site.
4. Ask `fits` and then `path`.
5. Prefer an existing definition over a new helper with the same role.

This workflow reduces repeated helpers and guessed signatures.

## Suggested agent instruction

The following instruction works for a coding agent with `monty_ask`.

```text
Before editing Monty code, ask the Mentat for the file surface and relevant
dependants. Use typed holes for unknown expressions. Apply only edits tied to
the current source hash. Ask impact before changing a public type. Remove all
holes, then run lint and tests.
```

## Safety and operation

Mentat analysis parses and checks source. It does not create an interpreter or
load native Python modules.

An `impact` request reads project source and proposed in-memory source. It does
not write either form.

The JSON-lines server processes requests one at a time. One malformed request
does not stop later requests.

The MCP cache uses a lock for concurrent callers. A content hash addresses
each source snapshot.

Standard output carries protocol messages only. Host diagnostics use standard
error.

## Current limits

The service reports checked structural equality rather than full behavioural
equivalence.

The function path search handles functions with one required argument. It does
not search methods, conversions, or effect constraints yet.

Monty function types do not carry effects. `fits` and `path` cannot prove that
a suggested call is pure.

Definition identity covers top-level functions, native declarations, types,
and bindings. Test blocks and hooks do not receive public identities.

Stable AST addresses belong to one source snapshot. Ask `holes` again after a
structural edit.

## Implementation map

The main implementation lives in these files.

| Area | File |
|---|---|
| Typed-hole syntax | `monty/ast.py`, `monty/parser.py` |
| Expected type flow | `monty/check.py` |
| Execution refusal | `monty/interp.py` |
| Analysis and protocol | `monty/mentat.py` |
| In-memory module overlays | `monty/modules.py` |
| CLI commands | `monty/cli.py` |
| MCP adapter | `monty/session.py` |
| Regression tests | `tests/test_mentat.py`, `tests/test_session.py` |

The Mentat reuses checker results. It does not keep a second type checker.
