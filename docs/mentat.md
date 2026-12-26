# The Mentat

The Mentat answers static questions about a Monty program for another program or agent that is editing it. It knows the type that a hole requires, what expressions would fit there, which definitions call a function, and what an edit would break. It never executes Monty code.

The protocol version is `monty-mentat/2`. [Version 2](#version-2) lists how it differs from version 1.

## Start it

Agents that use the Model Context Protocol should connect through [`monty mcp`](#mcp). The other two entry points are for scripts.

```sh
monty mentat .                                      # a request on each line
monty ask '{"ask":"surface","path":"main.mt"}' .    # one request
```

The final argument is the project root and defaults to the current directory. Each request is a single line of JSON, and each response is a single line of JSON. The long-running `monty mentat` process caches previous analysis results, making repeated queries about the same source text inexpensive. It exits when standard input closes. `monty ask` exits with status 0 for an answer and status 1 for a refusal.

## Requests

```json
{"ask": "fits", "path": "orders.mt", "at": "owed/body/0/value/right", "budget": 2000}
```

| Field | Type | Meaning |
|---|---|---|
| `ask` | string | The query |
| `path` | string | A file below the root, `main.mt` if left out |
| `source` | string | Text to use in place of the file's own |
| `fill` | object | Expressions to put in holes, by address |
| `at` | string | The address of a hole |
| `of` | string | The name of a definition |
| `budget` | integer | The most bytes the answer should take |

`source` lets an agent test a proposed edit before writing it to disk. The Mentat never modifies any file. Any field that a query does not accept is rejected by name, preventing a typo from silently being ignored.

Every response identifies its protocol version, whether the request succeeded, and whether the result is complete. Responses about a file also include the hash of the analysed text.

```json
{
  "protocol": "monty-mentat/2",
  "ok": true,
  "ask": "type-at",
  "complete": true,
  "source": {"path": "orders.mt", "hash": "454c29bd..."}
}
```

`complete` is `false` when a budget truncated the response, when a search timed out, or when a project file could not be read. A cached answer is stale once the source hash changes.

## Queries

| Query | Answer |
|---|---|
| `describe` | Every query with its fields, and the limits |
| `check` | Every mistake and hole in a file |
| `holes` | Each hole, its address and the type it needs |
| `type-at` | One hole's type, and the local names in scope |
| `fits` | Expressions that check in a hole, the likeliest first |
| `path` | Calls of one argument that lead from a value to the type |
| `surface` | What a file or package declares |
| `hash` | The four fingerprints of a definition |
| `dependents` | What uses a definition, across the project |
| `changed-since` | How the definitions of two texts differ |
| `impact` | What an unsaved edit would break |

## Holes

A hole is an expression written as `?`. It can appear anywhere an expression is valid. The checker infers the required type from the surrounding context, and `monty run`, `monty test`, and `monty lint` reject any program that still contains a hole.

```monty
type Order = {tax: num, total: num}

fn owed(order: Order) -> num {
  return order.total + ?
}
```

An address is a path through the syntax tree. For example, `owed/body/0/value/right` selects the right-hand side of the return expression in the first statement of `owed`. When a definition contains only one hole, the definition's name alone suffices as the address (meaning `owed` works above). A hole inside a layer has an address such as `Steady/ops/0/body/0/value`, and a hole inside a test starts with the test's name. Query `holes` again after editing a file because adding or removing statements shifts addresses below the edit.

`type-at` returns the required type both as formatted text in `required` and as a structured tree in `type_data`. Every type in the language maps to a distinct `kind` in `type_data`, allowing callers to inspect units, table row types, and `where` constraints without parsing text.

## What fits

```json
{"ask": "fits", "path": "orders.mt", "at": "owed"}
```

```json
{
  "expression": "order.tax",
  "type": "num",
  "kind": "field",
  "rank": 1,
  "reason": "field of order",
  "edit": {"at": "owed/body/0/value/right", "kind": "replace-expression", "text": "order.tax"}
}
```

| Rank | What it is |
|---|---|
| 0 | A name in scope |
| 1 | A field of a record, or a column of a table |
| 2 | A call with no arguments, or one value of a union |
| 3 | A call of the program's own function, or a `map` with one |
| 4 | An operation of a service |
| 5 | A step of arithmetic whose units work out |
| 6 | Json read `as` the type |
| 7 | A function or value of a package the file uses |
| 8 | A method |

The Mentat inserts each candidate expression into the hole and re-checks the entire file before returning it. Because of this check, a function marked `needs {}` is never offered a service operation, and `num[m]` is never offered where `num[s]` is required. However, types do not capture intent: in the example above, `order.total` satisfies the type checker just as well as `order.tax`.

The enclosing function that contains the hole is excluded from candidates because a recursive self-call type-checks in any return position. When filling an argument slot, the search prefers a variable whose name matches the parameter name.

`path` searches for nested single-argument calls such as `total(decode(raw))`. `depth` controls the maximum number of calls (from 0 to 6, defaulting to 3). It searches imported packages only when functions defined in the current file produce no valid path.

## Fill and check

`fill` substitutes expressions into holes before running the requested query.

```json
{"ask": "check", "path": "orders.mt", "fill": {"owed": "order.tax"}}
```

`check` returns `diagnostics`, `holes`, and—when `fill` is supplied—the resulting `text` ready to save. If the file fails to parse, `check` returns a single diagnostic while all other queries return a `parse-error` refusal.

## Surfaces

```json
{"ask": "surface", "path": "orders.mt"}
{"ask": "surface", "package": "stats"}
```

Each declaration includes `kind`, `name`, `type`, and `type_data`. Valid kinds are `type`, `function`, `value`, `service`, `layer`, `foreign-function`, `native-type`, and `native-function`. Private names starting with `_` are omitted. `needs` lists the services that a function reaches, `doc` contains its doc comment, and `members` lists definitions generated by `@derive`.

## Fingerprints

| Hash | Changes when |
|---|---|
| `source` | The text of the definition changes |
| `structure` | What it says changes, with layout and local names left out |
| `interface` | Something a caller can notice changes |
| `closure` | Its structure changes, or that of anything it rests on |

A function's interface comprises its type, its parameter names, the number of optional parameters, and the services that it `needs`. Parameter names are included because callers may pass arguments by name. A type's interface includes all of its fields, constraints, units, and derives. A service's interface includes its operations and default layer, while a layer's interface includes its parameters and required services.

The closure hash follows imports into other files and packages. Mutually recursive functions are distinguished accurately.

Equal fingerprints guarantee equal syntax structure. Expressions that behave the same but are written differently, such as `x + 0` and `x`, produce different fingerprints.

## What changed

`changed-since` compares two source texts, and `monty diff` compares two files.

```sh
monty diff before.mt after.mt
monty diff --json before.mt after.mt
```

```text
interface: work -> work
  was fn(x: num) -> num
  now fn(x: num) -> num needs { Clock }
```

| Change | Meaning |
|---|---|
| `interface` | Something a caller can notice changed |
| `implementation` | What it does changed, or it calls something else |
| `dependency` | Only something it rests on changed |
| `spelling` | Only layout, comments or local names changed |
| `renamed` | The same structure has another name |
| `added`, `removed` | It is new, or gone |

Each definition is assigned the first category in that table that applies. `tests` lists modified tests, and `statements_changed` indicates whether top-level side effects during module loading changed. `monty diff` exits with 0 for no change, 1 for a change, and 2 if a file cannot be read.

## Before an edit

`dependents` lists the definitions and tests that depend on a given definition.

```json
{"ask": "dependents", "path": "fees.mt", "of": "fee", "transitive": true}
```

```json
{
  "dependents": ["main.mt::invoice", "main.mt::report"],
  "sites": [{"path": "main.mt", "definition": "invoice"}, {"path": "main.mt", "definition": "report"}],
  "tests": [{"path": "main.mt", "test": "ten per cent"}]
}
```

`impact` accepts the proposed full text of a file and re-checks every file in the project against it.

```json
{"ask": "impact", "path": "fees.mt", "source": "fn fee(total: str) -> num { return 0 }\n"}
```

The response returns `interface_changes`, `diff`, and any newly introduced `diagnostics`. Each diagnostic identifies the file, line, and definition where the error occurs.

If a project file fails to parse, `unread` lists its path and reason, and `complete` is set to `false`. Project scans skip hidden directories as well as `build`, `dist`, `node_modules`, and `__pycache__`.

## Refusals

```json
{
  "protocol": "monty-mentat/2",
  "ok": false,
  "complete": true,
  "error": {
    "code": "unknown-definition",
    "message": "unknown definition 'maen'",
    "details": {"nearest": "mean"}
  }
}
```

The valid error codes are `bad-request`, `malformed-json`, `unknown-query`, `source-read`, `bad-source`, `parse-error`, `unknown-hole`, `unknown-definition`, `unknown-package`, `bad-depth`, `bad-budget`, `bad-snapshot`, `outside-root`, and `internal-error`. The server continues running after any refusal.

## Limits

- A request may be at most 4 MiB, and a source file may be at most 1 MiB.
- A project-wide query scans at most 2,000 files.
- `fits` and `path` evaluate at most 400 candidate expressions and time out after 3 seconds.
- The cache retains up to 128 analysed files.

The Mentat never reads files outside the project root. This restriction covers paths containing `..`, symlinks pointing outside the root, and `use` directives inside a request's `source` text. Installed package directories are the sole exception. Pipes and device files are refused.

The minimum `budget` is 64 bytes. When an answer exceeds the budget, the Mentat trims entries from the end of lists—starting with the least important list—until the response fits. Essential metadata fields are always preserved, ensuring that even a small budget produces a valid response.

## MCP

`monty mcp` exposes these queries to an agent alongside tools that execute code. Its single argument is the project directory.

```sh
claude mcp add monty -- monty mcp /path/to/project
```

| Tool | What it does |
|---|---|
| `monty_ask` | Answers a Mentat request, given as `request` |
| `monty_check` | Lists every mistake and hole in a `path` or in `source` |
| `monty_docs` | Prints a card of the guide, a package, or one name such as `stats.mean` |
| `monty_eval` | Runs `code` in a named `session` |
| `monty_test` | Runs the tests of a `path` or of `source` |
| `monty_reset` | Stops a session and forgets its names |

**`monty_eval` and `monty_test` execute code with your own user permissions.** That code can read, modify, and delete your files, run shell commands, and access the network without sandboxing. The project directory passed to `monty mcp` restricts only `monty_ask` and `monty_check`; it does not restrict executed programs. Allow an agent to invoke `monty_eval` or `monty_test` without confirmation only in environments where you would trust it with shell access.

Evaluations time out after 30 seconds by default, or after the number of seconds specified by `timeout` (up to 600). After a normal timeout, the session retains its defined bindings. If a program ignores cancellation and has to be killed, the session restarts and the response notes that it was reset. Clients may also cancel an in-flight call. Cancelled calls receive no response, meaning that if cancellation required killing the process, the next call starts with an empty session without explicit notice. Each session runs in its own subprocess (up to 16 concurrent sessions), preventing a crash in one session from affecting the server or other sessions. Calls targeting the same session run in arrival order.

Output printed by a program is returned in the response. Anything written to standard output through other channels is redirected to standard error, and standard input is closed, preventing user code from corrupting the MCP protocol stream. Very long output is truncated in the middle.

The server supports revision [2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28), where each request carries its protocol revision. Clients that open with `initialize` receive `2025-11-25`, `2025-06-18`, `2025-03-26`, or `2024-11-05`, matching what they requested.

## A way to work

To write new code:

1. Read `monty_docs` for the relevant part of the language.
2. Write the program with its types, tests, and `?` holes where you are unsure.
3. Pass the program to `monty_check`. Fix any errors while leaving the holes intact.
4. Query `fits` for each hole, followed by `path` if needed.
5. Call `check` with a `fill` map and save the resulting `text` once zero errors remain.
6. Run `monty_test`.

To modify existing code:

1. Query `dependents` with `transitive` set to `true`.
2. Query `impact` with the proposed text and revise it until `diagnostics` contains no unexpected errors.
3. Save the file, then run the tests listed by `dependents`.
4. Review `monty diff` before committing.

## Version 2

Version 1 occasionally told agents that certain changes were safe when they were not. Fixing those errors required changing the fingerprint format, meaning hashes from version 1 and version 2 cannot be compared.

- Adding a `needs` clause is now an interface change, as is modifying a service, a layer, a constraint, or a derive. Version 1 did not track any of these.
- Changing the fields of a type is now an interface change. Version 1 reported it as `implementation` because it hashed only the type's name.
- Renaming a parameter is now an interface change because callers can pass arguments by name. Version 1 reported it as `spelling`.
- Changing a function to call a different function of the same type—or swapping two calls such as `a() - b()` and `b() - a()`—is no longer ignored. Version 1 reported both as `spelling`.
- `dependency` now takes priority over `spelling`, preventing a comment change from hiding a change to a dependency.
- `fits` validates each candidate in place and excludes the enclosing function.
- Record fields are returned in the order in which they were written.
- `definition` is `null` for an error inside a test, and `test` supplies the test's name.
- Unknown fields in a request are rejected.

The fields `check`, `fill`, `package`, `scope`, `tests`, `needs`, `doc`, and `members` are new in version 2. All other responses keep their version 1 shape. `crates/monty-cli/tests/mentat/reference.json` stores version 1 responses for comparison.

## Where the code is

| Part | File |
|---|---|
| Requests, limits and commands | `crates/monty-cli/src/mentat.rs` |
| Addresses and normal form | `crates/monty-cli/src/mentat/shape.rs` |
| Definitions, fingerprints and diffs | `crates/monty-cli/src/mentat/definitions.rs` |
| `fits` and `path` | `crates/monty-cli/src/mentat/search.rs` |
| The protocol of `monty mcp` | `crates/monty-cli/src/mcp.rs` |
| Its tools and their processes | `crates/monty-cli/src/mcp/` |

Types, holes, and name resolution all come from `monty-check`. The Mentat does not perform its own analysis.
