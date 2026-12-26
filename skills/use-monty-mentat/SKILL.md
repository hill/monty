---
name: use-monty-mentat
description: Use Monty's Mentat static-analysis service before editing Monty source. Trigger for .mt files, typed holes, API discovery, type-directed completion, definition identity, semantic diffs, dependency questions, refactors, impact checks, or requests involving monty ask, monty mentat, or monty_ask.
---

# Use Monty Mentat

Ask the compiler before guessing about Monty code. Use the returned source
hash to keep every answer tied to one source snapshot.

Keep static inspection separate from execution. Use Mentat for analysis. Use
`monty_eval` or `monty run` only when the task calls for execution.

## Choose the transport

Prefer the first available transport.

1. Call the `monty_ask` MCP tool when the environment exposes it.
2. Run `monty ask '<json>' <root>` for one shell query.
3. Run `monty mentat <root>` for several JSON-lines requests.

The MCP server works in the folder it was started with. Pass the repository root
as the final CLI argument for `monty ask`.

Do not start `monty mentat` for one query. The one-shot command gives the same
answer with less process management.

## Follow the core loop

1. Find the project root and target `.mt` file.
2. Ask `describe` when the protocol version is unknown.
3. Ask `surface` before inventing a name or signature.
4. Ask `holes` before addressing an incomplete expression.
5. Record the response source hash.
6. Choose the narrowest query for the task.
7. Apply an edit only against the same source hash.
8. Query the changed source again.
9. Remove every typed hole.
10. Run `monty lint` and the relevant tests.

Set a 60-second process timeout through the agent tool for test commands. Stop
and report any command which reaches that limit.

## Choose the query

| Need | Query |
|---|---|
| Learn the protocol | `describe` |
| Find every incomplete expression | `holes` |
| Learn one hole's required type | `type-at` |
| Find values, fields, and calls which fit | `fits` |
| Find a short function composition | `path` |
| Inspect public definitions and checked types | `surface` |
| Get definition fingerprints | `hash` |
| Find direct or transitive callers | `dependents` |
| Compare two source snapshots | `changed-since` |
| Check a complete unsaved replacement | `impact` |
| List every mistake, or try expressions in holes with `fill` | `check` |

Read [references/protocol-and-examples.md](references/protocol-and-examples.md)
when forming requests or interpreting responses.

## Inspect before editing

Ask `surface` for each relevant package entry file. Treat its checked types as
the source of truth.

Ask `dependents` before changing a public function, type, native declaration,
or top-level binding. Set `transitive` to `true` for refactors.

Ask `hash` when identity matters. Compare the correct fingerprint for the
question.

- Use `source` to detect exact text changes.
- Use `structure` to detect local checked changes.
- Use `interface` to detect public contract changes.
- Use `closure` to detect transitive meaning changes.

## Fill typed holes

Insert `?` only when an expression remains unknown. Keep the surrounding code
valid enough for the checker to infer an expected type.

Ask `holes` after inserting it. Do not guess its AST address.

Ask `fits` next. Prefer candidates in this order.

1. Existing local values.
2. Existing fields.
3. Existing calls with available arguments.
4. A short result from `path`.
5. A new helper after existing definitions fail.

Treat each returned `edit` as a proposal. Mentat does not write files.

Check the current source hash before applying the proposal. Ask `holes` again
after any structural edit because AST addresses can move.

Inspect any suggested call before use. Each candidate checks in place, and that
says nothing about whether it means what you want.

## Work with unsaved source

Include the complete current file in `source` when the file differs from disk.
Use the same override for `surface`, `holes`, `fits`, `path`, and `hash`.

Send the complete proposed file to `impact`. The service compares it with the
disk version and rechecks every Monty file below the root.

Never send a fragment to `impact`. A fragment would replace the entire target
file and produce irrelevant failures.

## Refactor a public contract

Use this sequence before writing files.

1. Ask `hash` for the target definition.
2. Ask transitive `dependents` for the caller graph.
3. Build the complete proposed source in memory.
4. Ask `impact` with that source.
5. Inspect every new diagnostic and its owning definition.
6. Update the proposal until no unexplained diagnostic remains.
7. Write the related files as one planned change.
8. Run `monty diff` or `changed-since`.
9. Run lint and tests.

Do not dismiss an existing project failure as new impact. The response already
filters failures present before the proposal.

## Review semantic changes

Use `changed-since` for in-memory source. Use the CLI for two files.

```sh
monty diff before.mt after.mt --json
```

Interpret classifications precisely.

- `spelling` changes text while checked structure stays equal.
- `implementation` changes local checked structure.
- `interface` changes a public name, kind, checked type, parameter name or the
  services a function `needs`.
- `dependency` changes only a transitive dependency.
- `renamed` links removed and added definitions with equal structure.
- `added` and `removed` change the definition set.

Do not describe equal structure as proven behavioural equivalence. Mentat does
not prove that two different expressions produce the same value.

## Respect response state

Require `ok` to equal `true` before reading query data.

When `ok` is `false`, inspect `error.code`, `error.message`, and any
`error.details`. Correct the request before retrying.

When `complete` is `false`, raise the budget or request a narrower result. Do
not assume an omitted candidate or diagnostic does not exist.

Treat a changed source hash as stale analysis. Repeat the query against the
new snapshot.

Do not strip hashes from notes or intermediate plans. They are the concurrency
guard between analysis and edits.

## Apply edits safely

Use the returned `edit.text` as the replacement expression. Use `edit.at` to
confirm the target hole from the latest `holes` response.

Locate the source expression through the fresh address and location. Verify
that the source still contains `?` before replacing it.

Use the repository's normal patch tool. Do not add a Mentat write endpoint or
edit through protocol output.

After applying an edit, ask `holes` again. Continue until the response contains
an empty `holes` list.

## Validate the result

Run these checks after Monty edits.

```sh
monty lint
monty test
```

Run repository tests when the project supplies them. Use their configured
timeout and stop any process which hangs.

For a public refactor, run a final transitive `dependents` query and semantic
diff. Confirm that each changed caller appears in the intended edit.

## Handle limits honestly

Remember these current boundaries.

- `path` composes functions with one required argument.
- `path` searches three calls by default and accepts at most six.
- `fits` and `path` do not prove that a value is the right one.
- Fingerprints compare checked structure rather than all runtime behaviour.
- Test blocks and hooks have no public definition fingerprint.
- AST addresses belong to one source snapshot.

Do not work around a limit with `monty_eval` unless execution belongs in the
user's task. Report the limit and use ordinary source inspection instead.
