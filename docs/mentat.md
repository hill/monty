# The Mentat

The Mentat answers questions about a Monty program for the program that is
writing it. It knows the type a gap needs, what would fit there, who calls a
function and what an edit would break. It never runs Monty code.

The current protocol is `monty-mentat/2`, which the `monty` binary speaks. The
Python toolchain in `monty/` still speaks version 1, and
[Version 2](#version-2) lists what changed.

## Start it

Agents that speak the Model Context Protocol should use [`monty mcp`](#mcp).
The other two ways in are for scripts.

```sh
monty mentat .                                      # a request on each line
monty ask '{"ask":"surface","path":"main.mt"}' .    # one request
```

The last argument is the project root and defaults to the current folder. Each
request is one line of JSON, and so is each answer. The process keeps what it has
worked out, so a second question about the same text costs little. It stops at the
end of its input. `monty ask` exits with 0 for an answer and 1 for a refusal.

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

`source` lets an agent ask about an edit before it writes one. Nothing here ever
writes a file. A field the query does not take is refused by name, so a slip in
spelling cannot pass for an answer.

Every answer says which protocol it is in, whether it worked and whether it is
whole. Answers about a file also carry the hash of the text they are about.

```json
{
  "protocol": "monty-mentat/2",
  "ok": true,
  "ask": "type-at",
  "complete": true,
  "source": {"path": "orders.mt", "hash": "454c29bd..."}
}
```

`complete` is `false` when a budget cut something, when a search ran out of time
or when a file of the project could not be read. An answer is stale once the hash
of the text is different.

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

A hole is an expression written `?`. It can stand wherever an expression can. The
checker works out what it needs from what is around it, and `monty run`, `monty
test` and `monty lint` refuse a program that still has one.

```monty
type Order = {tax: num, total: num}

fn owed(order: Order) -> num {
  return order.total + ?
}
```

An address is a path through the syntax. `owed/body/0/value/right` is the right
side of what the first statement of `owed` returns. An address that names a whole
definition will do when there is one hole inside it, so `owed` works here too. A
hole in a layer reads `Steady/ops/0/body/0/value`, and one in a test starts with
the test's name. Ask `holes` again after an edit, since a new statement moves the
ones below it.

`type-at` gives the type as text in `required` and as a tree in `type_data`.
The tree has a `kind` for every type in the language, so a unit, the row of a
table and the `where` of a constraint can each be read without parsing.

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

Each one is put in the hole and the file is checked again before it is offered.
So a function that says `needs {}` is never offered an operation of a service,
and `num[m]` is never offered where `num[s]` belongs. A type says nothing about
meaning, though. `order.total` fits the hole above as well as `order.tax` does.

The function a hole is in is left out, because a call to itself fits every return.
An argument prefers a value with the parameter's name.

`path` looks for calls one around another, such as `total(decode(raw))`. `depth`
is the most calls, from 0 to 6, and 3 if left out. It looks in the packages a file
uses only when the file's own functions lead nowhere.

## Fill and check

`fill` puts expressions in holes and asks the question of the result.

```json
{"ask": "check", "path": "orders.mt", "fill": {"owed": "order.tax"}}
```

`check` answers with `diagnostics`, `holes` and, after a `fill`, the `text` that
was checked. That text is ready to save. A file that does not parse is one
diagnostic here, and the refusal `parse-error` to the other queries.

## Surfaces

```json
{"ask": "surface", "path": "orders.mt"}
{"ask": "surface", "package": "stats"}
```

Each declaration has a `kind`, a `name`, a `type` and its `type_data`. The kinds
are `type`, `function`, `value`, `service`, `layer`, `foreign-function`,
`native-type` and `native-function`. A name that starts with `_` is private and
left out. `needs` lists the services a function reaches, `doc` is its comment, and
`members` holds what a derive wrote.

## Fingerprints

| Hash | Changes when |
|---|---|
| `source` | The text of the definition changes |
| `structure` | What it says changes, with layout and local names left out |
| `interface` | Something a caller can notice changes |
| `closure` | Its structure changes, or that of anything it rests on |

The interface of a function is its type, the names of its parameters, how many of
them a caller may leave out, and the services it `needs`. Names count because any
argument may be given by name. The interface of a type is all of its fields,
constraints, units and derives. A service has its operations and its default
layer, and a layer has its parameters and what it needs in turn.

The closure follows imports into other files and packages. Functions that call
each other are told apart.

Equal fingerprints mean equal structure. `x + 0` and `x` do the same thing and
have different ones.

## What changed

`changed-since` compares two texts and `monty diff` compares two files.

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

Each definition gets the first of these that is true. `tests` lists the tests that
changed, and `statements_changed` says whether the file does something else as it
loads. `monty diff` exits with 0 for no change, 1 for a change and 2 for a file it
cannot read.

## Before an edit

`dependents` gives the definitions and tests that use one.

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

`impact` takes the whole text of a file as it would be, and checks every file of
the project against it.

```json
{"ask": "impact", "path": "fees.mt", "source": "fn fee(total: str) -> num { return 0 }\n"}
```

It gives `interface_changes`, the `diff`, and the `diagnostics` that were not
there before. Each diagnostic names the file, line and definition.

When a file of the project does not parse, `unread` gives its path and why, and
`complete` is `false`. A search of the project skips hidden folders, `build`, `dist`, `node_modules` and
`__pycache__`.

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

The codes are `bad-request`, `malformed-json`, `unknown-query`, `source-read`,
`bad-source`, `parse-error`, `unknown-hole`, `unknown-definition`,
`unknown-package`, `bad-depth`, `bad-budget`, `bad-snapshot`, `outside-root` and
`internal-error`. The process goes on after any of them.

## Limits

- A request is at most 4 MiB and a source file at most 1 MiB.
- A question about the project looks through at most 2,000 files.
- `fits` and `path` try at most 400 expressions and stop after 3 seconds.
- 128 analysed files are kept.

Nothing outside the root is read. That holds for a path with `..` in it, for a
link that leads out and for a `use` in the text of a request. The folders that
packages are installed in are the one exception. A pipe or a device is refused.

A `budget` is at least 64 bytes. Lists lose entries from the end until the answer
fits, the least important list first. Fields that say what the answer is always
stay, so a small budget can be passed.

## MCP

`monty mcp` serves these questions to an agent, along with other tools. The argument is the
folder to work in.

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

**`monty_eval` and `monty_test` run code with your own access.** That code can
read, change and delete your files, start commands and use the network. There is
no sandbox. The folder given to `monty mcp` limits what `monty_ask` and
`monty_check` read, and it does not limit a program. Let an agent call these two
without asking only where you would let it use your shell.

An evaluation stops after 30 seconds unless `timeout` gives another number, up to
600. The session keeps its names when that happens. A program that will not stop is
killed, and then the session starts again and the answer says so. A client can also
cancel a call. That call gets no answer, so if its program had to be killed, the
session is empty the next time with nothing to say so. Each session is a process of its own, at most 16 at once, so a
crash in one leaves the server and the others running. Calls to one session run in
the order they came.

Whatever a program prints comes back in the answer. What it writes to standard
output by other means goes to standard error, and standard input is empty, so
nothing it does can reach the protocol. Long output loses its middle.

The server follows revision
[2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28), in which
each request says which revision it is in. A client that opens with `initialize`
gets 2025-11-25, 2025-06-18, 2025-03-26 or 2024-11-05, whichever it asks for.

## A way to work

To write something new:

1. Read `monty_docs` for the part of the language you need.
2. Write the program with its types and tests, and `?` where you are unsure.
3. Give it to `monty_check`. Fix the mistakes and leave the holes.
4. Ask `fits` for each hole, then `path`.
5. Ask `check` with a `fill`, and save the `text` once it has no mistakes.
6. Run `monty_test`.

To change something that others use:

1. Ask `dependents` with `transitive`.
2. Ask `impact` with the new text, and change it until nothing in `diagnostics`
   is a surprise.
3. Save, then run the tests that `dependents` named.
4. Read `monty diff` before you commit.

## Version 2

Version 1 told an agent that some changes were safe when they were not. The
fingerprints had to change to put that right, so hashes from the two versions
cannot be compared.

- A new `needs` is a change of interface. So is a change to a service, a layer, a
  constraint or a derive. Version 1 knew none of these.
- A change to the fields of a type is a change of interface. Version 1 called it
  `implementation`, because it hashed only the type's name.
- A new name for a parameter is a change of interface, since callers may use it.
  Version 1 called it `spelling`.
- A function that calls another one of the same type has changed. So has one that
  swaps two calls, as in `a() - b()` and `b() - a()`. Version 1 called both
  `spelling`.
- `dependency` comes before `spelling`, so a new comment cannot hide a change
  further down.
- `fits` checks each candidate in place, and never offers the function the hole is
  in.
- The fields of a record come in the order they were written.
- `definition` is `null` for a mistake inside a test, and `test` names the test.
- An unknown field in a request is refused.

`check`, `fill`, `package`, `scope`, `tests`, `needs`, `doc` and `members` are new.
Other answers have the shape they had, and
`crates/monty-cli/tests/mentat/reference.json` holds version 1's to compare with.

## Where the code is

| Part | File |
|---|---|
| Requests, limits and commands | `crates/monty-cli/src/mentat.rs` |
| Addresses and normal form | `crates/monty-cli/src/mentat/shape.rs` |
| Definitions, fingerprints and diffs | `crates/monty-cli/src/mentat/definitions.rs` |
| `fits` and `path` | `crates/monty-cli/src/mentat/search.rs` |
| The protocol of `monty mcp` | `crates/monty-cli/src/mcp.rs` |
| Its tools and their processes | `crates/monty-cli/src/mcp/` |

Types, holes and what each name refers to all come from `monty-check`. The Mentat
has no analysis of its own.
