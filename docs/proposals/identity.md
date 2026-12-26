# Cell identity

> Design note. Identities and seeds are implemented, in
> `crates/monty-cli/src/notebook/analysis.rs`. The result cache on disk is not.

> A cell's identity is what it computes, not what it is called or where it
> sits.

Every cell follows one rule. The identity is a hash of the cell's meaning and of
the identities it depends on. Names stay as anchors for people. Hashes carry
everything the machine needs, and they never enter the source file.

## Definition

```text
identity(cell) = sha256(
  VERSION,
  canonical_source(cell),
  sorted(sha256(f) for f in project_files(cell)),
  sorted(identity(d) for d in dependencies(cell)),
)
```

`canonical_source` is the cell as the formatter prints it, with comments and
blank lines dropped, because they cannot change a result. This follows Unison,
which hashes the term and not the text.

`project_files` are the project's own modules that the cell reaches through
`use`. They go in by content and not by path, so a project can move. A package in
the binary is left out.

`dependencies` is the notebook's graph. A Markdown cell and a cell that does not
parse have no identity.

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

A stable seed. The first 64 bits of the identity seed whatever is random in the
cell. Its samples change when the cell or an ancestor changes, and at no other
time. A typo mended in the introduction leaves the histogram three cells down
alone.

A key for live values. While a session runs, a value is kept under its cell's
identity and the slider positions it depends on. A cell that is out of date is
one whose key has changed.

## The cache on disk

This part is a proposal.

A result cache. Each ready cell's rendered outputs go into the SQLite cache
keyed by identity and by the slider values in its closure.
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
and `blocked`. The kernel's `notebook` request adopts the editor's source and
returns the payload, so it can return cached states with no new message. The browser notebook prints the status in the
cell header and needs a `.cached` style. The VS Code controller sends the
request when a notebook opens and replaces each cached cell's outputs through
an execution that ends with no success flag, so the cell shows outputs but
no tick and no count.

## Limitations

Provider changes are invisible to the identity. A cached detection from an
older model restores as it was. The provenance line names the model, and a
run refreshes it.

A restored notebook has no values until a cell runs, so a slider first has to
run its own cell.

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
