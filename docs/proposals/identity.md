# Cell identity

> Design note. Not implemented.

> A cell's identity is what it computes, not what it is called or where it
> sits.

`docs/notebook.md` says a named cell uses its name as identity and an
anonymous cell uses a content hash. This note replaces that rule with one
rule for every cell. The identity is a hash of the cell's meaning and of the
identities it depends on. Names stay as anchors for people. Hashes carry
everything the machine needs, and they never enter the source file.

## Definition

```text
identity(cell) = sha256(
  IDENTITY_VERSION,
  canonical_source(cell),
  sorted(identity(d) for d in dependencies(cell)),
)
```

`canonical_source` is the cell's program as the formatter prints it, with
comments and blank lines dropped. The formatter already knows the one Monty
style (`monty/format.py`, `Formatter.program`), so two cells that mean the
same thing print the same text. Comments and blank lines are removed rather
than normalised, because they cannot change a result. This follows Unison,
which hashes the term and not the text.

`dependencies(cell)` is the graph the notebook already derives from the AST
(`NotebookDocument.dependencies` in `monty/cells.py`). Markdown cells and
cells that fail to parse have no identity.

Three cells show the rule.

```monty
# %% load
let photo = image("assets/desk.jpg")

# %% count
let mugs = photo.count("mug")

# %% report
print(mean(mugs))
```

Renaming `count` to `detect` changes nothing. Adding a comment to `load`
changes nothing. Inserting an unrelated Markdown cell between them changes
nothing. Changing `"mug"` to `"cup"` changes the identity of `count` and of
`report`, and leaves `load` alone.

## What it buys

A stable seed. Today the seed is `sha256(revision + name or source)`
(`monty/notebook.py:176-181`), and `revision` is the hash of the whole file.
Any edit anywhere reseeds every stochastic cell, so a typo fix in the
introduction changes the histogram three cells down. With the identity as
the seed, a cell's samples change only when the cell or an ancestor changes.

A result cache. Each ready cell's rendered outputs go into the SQLite cache
(`monty/cache.py`) keyed by identity and by the slider values in its closure.
Reopening the notebook, or restarting the kernel, restores outputs for every
cell whose identity still has a row. This is what Nextflow's `-resume` and
Bazel's action cache do for pipelines, applied to cells.

Shared results. Two notebooks that contain the same cell with the same
ancestors share one row, the property Nix gets from hashing inputs.

## Rules

1. The cache SHOULD store only ready cells. An error is never cached, because
   a missing file or an unreachable model is a fact about the machine, not
   about the cell.
2. A restore SHOULD check every recorded input before it shows an output.
   The row records the content hash of each file the cell read and the path
   of each artifact it rendered. If a file changed or an artifact is gone,
   the cell stays stale.
3. A run SHOULD NOT skip execution because a row exists. Values are not
   serialisable and later cells need them. Model calls are already cached by
   content, so re-execution costs little. The result cache is for display at
   open time and after a restart.
4. Identities SHOULD NOT appear in the source file. `docs/notebook.md`,
   "What is committed", lists what the file holds. Identities live in the
   cache and in the kernel's payload only.
5. Names SHOULD stay the human anchor. The status bar, the browser header and
   `monty export` error messages use the name. Nothing else does.

Against the DESIGN.md decision checklist, identity is a general property of
notebook programs, it preserves the dependency structure the language
already derives, and it is provider-independent. It needs no new syntax.

## Protocol

A restored cell has the status `cached`, beside `ready`, `stale`, `error`
and `blocked`. `cell_payload` gains an `identity` field with the first twelve
hex digits, for display and debugging.

The kernel's `notebook` request (`monty/kernel.py`) adopts the editor's
source and returns the payload, so it already returns cached states once
`load_source` restores them. The browser notebook prints the status in the
cell header and needs a `.cached` style. The VS Code controller sends the
request when a notebook opens and replaces each cached cell's outputs through
an execution that ends with no success flag, so the cell shows outputs but
no tick and no count.

## Limitations

Frames and crops are written to a per-process temporary directory
(`monty/media.py:20-30`) with names derived from a content hash. A restored video
cell will usually fail the artifact check until scratch files move under the
cache directory with content-derived names. That is the next piece of work.

Provider changes are invisible to the identity. A cached detection from an
older model restores as it was. The provenance chips name the model, and a
run refreshes it.

A restored notebook has no interpreter until a cell runs, so moving a slider
first reports "run its cell first". Acceptable for now.

## Proposed implementation

- `monty/identity.py` (new). `canonical_source(cell)` builds a `Formatter`
  with `comments` and `blank_lines` emptied and prints the parsed cell.
  `cell_identities(document, graph)` walks cells in source order and returns
  one identity or `None` per cell. It lives outside `cells.py` because
  `format.py` already imports `cells.py`.
- `monty/cache.py`. A `cells` table with `get_cell(key)` and
  `put_cell(key, value)`. The key becomes `sha256(RESULT_VERSION, identity,
  sorted slider overrides in the closure)`.
- `monty/display.py`. `RenderBundle.to_json()` and `from_json()` with
  artifacts encoded as `{"__artifact__": path, "media_type": mime}`, so the
  existing `serializable(artifact_url)` works after a round trip.
- `monty/runtime.py`. Record `(path, content_hash)` for every model call
  beside `_events`, with `take_inputs()`. Paths go into the cache row only,
  never into a payload.
- `monty/notebook.py`. `load_source` computes identities after the graph and
  restores matching rows as `CellState(status="cached", ...)`. `run` seeds
  from the identity and calls `put_cell` after each ready cell.
- `monty/kernel.py`. No change. The `notebook` method already returns the
  payload.
- `editors/vscode/extension.js`. `Kernel.restore()` called from
  `onDidOpenNotebookDocument`, a `$(database) cached` status bar item, and a
  `monty.notebook.restoreOutputs` setting, default true, because this starts
  the kernel on open rather than on first run.
- Tests. `tests/test_identity.py` checks that whitespace, comments, names and
  unrelated cells leave identities alone and that an edit moves exactly the
  transitive dependents. `tests/test_notebook.py` checks a stable seed across
  an unrelated edit, restore of unchanged cells in a second session, no
  restore after an input file changes, no restore of errors, and the slider
  override in the key. `tests/test_kernel.py` checks the `notebook` request
  after a restart. `tests/test_display.py` checks the bundle round trip.
- `docs/notebook.md`. The "Cell identity" section points here.

## Sources

- Unison, [The big idea](https://www.unison-lang.org/docs/the-big-idea/).
  Definitions identified by the hash of their content, so renames are free
  and caches never go stale.
- Dolstra,
  [The Purely Functional Software Deployment Model](https://edolstra.github.io/pubs/phd-thesis.pdf)
  (PhD thesis, Utrecht University, 2006). Nix, where an output's path is a
  hash of every input that produced it.
- Merkle,
  [A Digital Signature Based on a Conventional Encryption Function](https://doi.org/10.1007/3-540-48184-2_32)
  (CRYPTO 1987). Hash trees, the reason a cell's hash can include its
  dependencies' hashes.
- Chacon and Straub,
  [Pro Git, the chapter on Git objects](https://git-scm.com/book/en/v2/Git-Internals-Git-Objects).
  Content-addressed storage in the tool every monty notebook already lives
  in.
- Nextflow,
  [Cache and resume](https://www.nextflow.io/docs/latest/cache-and-resume.html).
  Task identity as a hash of inputs and script, and what invalidates it.
- Bazel, [Remote caching](https://bazel.build/remote/caching). The action
  cache keyed by a hash of the command and its inputs.
- marimo, [Reactivity](https://docs.marimo.io/guides/reactivity/). The cell
  dependency graph derived from code rather than from cell order.
