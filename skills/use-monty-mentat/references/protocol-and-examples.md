# Mentat protocol and examples

Use this reference for exact request shapes, response handling, and worked
agent loops.

## Contents

- Transport forms
- Shared fields
- Discover an API
- Fill a field hole
- Find a function path
- Check a public refactor
- Review a semantic diff
- Use MCP
- Handle errors and budgets
- Read structured types

## Transport forms

Use MCP when `monty_ask` exists.

```json
{
  "request": {
    "ask": "surface",
    "path": "orders.mt"
  }
}
```

Use the one-shot CLI from a shell.

```sh
monty ask '{"ask":"surface","path":"orders.mt"}' /workspace/project
```

Use the warm JSON-lines server for a batch.

```sh
monty mentat /workspace/project
```

Then send one request per input line.

```json
{"ask":"surface","path":"orders.mt"}
{"ask":"holes","path":"orders.mt"}
```

## Shared fields

Every successful response contains these fields.

```json
{
  "protocol": "monty-mentat/2",
  "ok": true,
  "ask": "surface",
  "complete": true
}
```

Most source queries also return this object.

```json
{
  "source": {
    "path": "orders.mt",
    "hash": "454c29bd80aeff22cfb011293aa817c85ad452cdf52d74fdd7be27b4c3e931c4"
  }
}
```

Pass `source` in a request to analyse unsaved content.

```json
{
  "ask": "holes",
  "path": "orders.mt",
  "source": "fn answer() -> num { return ? }\n"
}
```

## Discover an API

Start with this request.

```json
{"ask":"surface","path":"orders.mt","budget":4000}
```

Read the public definitions and their checked types.

```json
{
  "definitions": [
    {
      "kind": "type",
      "name": "Order",
      "type": "{tax: num, total: num}"
    },
    {
      "kind": "function",
      "name": "owed",
      "type": "fn(order: Order) -> num"
    }
  ]
}
```

Use these signatures instead of guessing a helper or parameter order.

## Fill a field hole

Given this source:

```monty
type Order = {
  tax: num,
  total: num,
}

fn owed(order: Order) -> num {
  return order.total + ?
}
```

Discover the address.

```json
{"ask":"holes","path":"orders.mt"}
```

The response contains this hole.

```json
{
  "address": "owed/body/0/value/right",
  "definition": "owed",
  "required": "num",
  "location": {"line": 7, "col": 24}
}
```

Ask what fits.

```json
{
  "ask": "fits",
  "path": "orders.mt",
  "at": "owed/body/0/value/right"
}
```

The leading candidates include both record fields.

```json
{
  "candidates": [
    {
      "expression": "order.tax",
      "type": "num",
      "kind": "field",
      "rank": 1,
      "edit": {
        "kind": "replace-expression",
        "at": "owed/body/0/value/right",
        "text": "order.tax"
      }
    },
    {
      "expression": "order.total",
      "type": "num",
      "kind": "field",
      "rank": 1
    }
  ]
}
```

Choose `order.tax` from the program's intent. Apply it only when the current
source hash matches the response.

Ask `holes` again. Expect an empty list before running code.

## Find a function path

Given this source:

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

Ask for a composition.

```json
{
  "ask": "path",
  "path": "report.mt",
  "at": "report/body/0/value",
  "depth": 3
}
```

The first path has this shape.

```json
{
  "expression": "total(decode(raw))",
  "type": "num",
  "steps": 2,
  "edit": {
    "kind": "replace-expression",
    "at": "report/body/0/value",
    "text": "total(decode(raw))"
  }
}
```

Inspect `decode` and `total` before applying the call chain. `surface` lists the
services each one `needs`.

## Check a public refactor

Suppose `fees.mt` currently accepts a number.

```monty
fn fee(total: num) -> num {
  return total * 0.1
}
```

Find all callers first.

```json
{
  "ask": "dependents",
  "path": "fees.mt",
  "of": "fee",
  "transitive": true
}
```

A cross-file response uses `path::definition` labels.

```json
{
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

Check the complete proposed replacement without writing it.

```json
{
  "ask": "impact",
  "path": "fees.mt",
  "source": "fn fee(total: str) -> num { return 0 }\n"
}
```

New project failures name their owning definitions.

```json
{
  "interface_changes": ["fee"],
  "diagnostics": [
    {
      "path": "main.mt",
      "definition": "invoice",
      "message": "argument wants str, got num"
    }
  ]
}
```

Update the proposal and its callers before writing any source.

## Review a semantic diff

Compare two in-memory snapshots.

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

Read `implementation` as a local checked change.

```json
{
  "definitions": [
    {
      "before": "rate",
      "after": "rate",
      "change": "implementation"
    }
  ]
}
```

Use file input through the CLI when possible.

```sh
monty diff before.mt after.mt --json
```

The CLI exits with one when it finds a change. Treat that exit as a diff
result rather than a command failure.

## Use MCP

Call `monty_ask` for static questions. It never evaluates Monty source.

Call `monty_eval` and `monty_test` only for intentional execution. They run with
the user's own access. Bindings persist inside a named session.

Call `monty_check` for every mistake and hole in a file or in unsaved text. Call
`monty_docs` for the guide and the packages.

Do not use `monty_eval` to discover a type, caller, or semantic change. Static
queries give stable hashes and avoid effects.

## Handle errors and budgets

An error response has this shape.

```json
{
  "protocol": "monty-mentat/2",
  "ok": false,
  "complete": true,
  "error": {
    "code": "unknown-hole",
    "message": "expected one hole at 'owed', found 0",
    "details": {"holes": []}
  }
}
```

Correct the request according to `error.code`. Do not read absent query data.

Use `budget` as a preferred byte count.

```json
{
  "ask": "fits",
  "path": "orders.mt",
  "at": "owed/body/0/value/right",
  "budget": 1200
}
```

When `complete` is `false`, repeat with a larger budget or narrower query.
Required fields can exceed the budget.

## Read structured types

Use `type_data` when comparing types in code. Use the display form in prose.

```json
{
  "display": "fn(order: Order) -> num",
  "kind": "function",
  "parameters": [
    {
      "name": "order",
      "required": true,
      "type": {
        "display": "Order",
        "kind": "record",
        "name": "Order"
      }
    }
  ],
  "returns": {
    "display": "num",
    "kind": "primitive",
    "name": "num"
  }
}
```

Structured types can represent primitives, opaque types, collections, tuples,
records, functions, optionals, distributions, literals, unions, refinements,
and variables.
