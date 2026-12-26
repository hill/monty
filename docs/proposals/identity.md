# Cell identity

> Design note. Identities and seeds are implemented, in
> `crates/monty-cli/src/notebook/analysis.rs`. The result cache on disk is not.

> A cell's identity depends on what it computes, not on its name or its position
> in the notebook.

Every cell follows one rule: its identity is a hash of the cell's code and the
identities of the cells that it depends on. Cell names remain as readable labels
for people. Hashes supply all the tracking that the runtime needs, and Monty
never writes them into the source file.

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
blank lines removed because they cannot change the result. This follows Unison,
which hashes the parsed syntax term rather than the raw source text.

`project_files` are the project's own modules that the cell imports through
`use`. These files are hashed by content rather than by path, which means that
you can move the project directory without invalidating cell identities.
Built-in packages bundled inside the binary are excluded.

`dependencies` comes from the notebook's dependency graph. Markdown cells and
cells that fail to parse have no identity.

Three cells illustrate this rule:

```monty
# %% load
let photo = image("assets/desk.jpg")

# %% count
let mugs = photo.count("mug")

# %% report
print(mean(mugs))
```

Renaming `count` to `detect` leaves every identity unchanged. Adding a comment
to `load` or inserting an unrelated Markdown cell between them also leaves
every identity unchanged. Changing `"mug"` to `"cup"` updates the identities of
`count` and `report`, while the identity of `load` stays the same.

## Benefits

**Deterministic random seeds.** The first 64 bits of a cell's identity seed any
randomness in that cell. Its samples change only when the cell itself or one of
its ancestors changes. Fixing a typo in an introduction cell no longer changes
the histogram three cells later.

**Keys for live values.** While a session runs, the runtime stores each computed
value under its cell's identity combined with the slider values that the cell
depends on. A cell becomes stale whenever that combined key changes.

## The cache on disk

This section is an unimplemented proposal.

**Result cache.** The runtime would save each ready cell's rendered outputs in
an SQLite cache, keyed by the cell's identity and the slider values in its
dependency closure. When you reopen a notebook or restart the kernel, Monty
would restore the cached outputs for every cell that still has a matching row.
This applies the caching model from Nextflow's `-resume` flag and Bazel's
action cache to notebook cells.

**Shared results.** Two notebooks that contain the same cell with the same
ancestors would share a single cache entry, much as Nix shares build outputs
whose input hashes match.

## Rules

1. The cache SHOULD store only ready cells. It must never cache errors, because
   a missing file or an unreachable model reflects the state of the machine
   rather than the cell's code.
2. Before displaying a cached output, restoring SHOULD verify every recorded
   input. Each cache entry records the content hash of every file that the cell
   read and the path of every artifact that it rendered. If a file has changed
   or an artifact is missing, the cell stays stale.
3. A notebook run SHOULD NOT skip execution just because a cache entry exists.
   Runtime values are not serialisable, and downstream cells still need them.
   Because model calls are already cached by content, re-running a cell is
   cheap. The result cache exists to display outputs quickly when you open a
   notebook or restart the kernel.
4. Identities SHOULD NOT appear in the source file. `docs/notebook.md`, in the
   section "What is committed", lists what the source file stores. Identities
   live only in the cache and in kernel messages.
5. Cell names SHOULD remain the human-readable anchor. The status bar, the
   browser cell header and `monty export` error messages use the name. Internal
   lookups rely on identities instead.

Evaluated against the `DESIGN.md` decision checklist, cell identity is a
general property of notebook programs. It preserves the dependency structure
that the language already derives, works independently of any model provider
and requires no new syntax.

## Protocol

A restored cell would have the status `cached`, alongside `ready`, `stale`,
`error` and `blocked`. Because the kernel's `notebook` request already accepts
the editor's source and returns the notebook payload, it can include cached
statuses without adding a new message type. The browser notebook displays this
status in the cell header and would need a `.cached` CSS style. The VS Code
controller sends that request when a notebook opens. It would replace each
cached cell's outputs through an execution that finishes with no success flag,
displaying the outputs without a tick mark or an execution count.

## Limitations

Changes to a model provider are invisible to a cell's identity. A cached
detection produced by an older model would restore unchanged. The provenance
line identifies the model that produced the result, and running the cell again
refreshes the output.

A restored notebook has no live runtime values until a cell runs. Moving a
slider therefore requires running its own cell first.

## Sources

- Unison, [The big idea](https://www.unison-lang.org/docs/the-big-idea/).
  Definitions identified by the hash of their content, which makes renames free
  and prevents caches from going stale unnecessarily.
- Dolstra,
  [The Purely Functional Software Deployment Model](https://edolstra.github.io/pubs/phd-thesis.pdf)
  (PhD thesis, Utrecht University, 2006). Nix, where the path of a build output
  is a hash of every input that produced it.
- Merkle,
  [A Digital Signature Based on a Conventional Encryption Function](https://doi.org/10.1007/3-540-48184-2_32)
  (CRYPTO 1987). Hash trees, which allow a cell's hash to include the hashes of
  its dependencies.
- Chacon and Straub,
  [Pro Git, the chapter on Git objects](https://git-scm.com/book/en/v2/Git-Internals-Git-Objects).
  Content-addressed storage in the version-control tool that already manages
  Monty notebooks.
- Nextflow,
  [Cache and resume](https://www.nextflow.io/docs/latest/cache-and-resume.html).
  Task identity as a hash of inputs and script, along with the rules that
  invalidate it.
- Bazel, [Remote caching](https://bazel.build/remote/caching). The action
  cache keyed by a hash of the command and its inputs.
- marimo, [Reactivity](https://docs.marimo.io/guides/reactivity/). Deriving the
  cell dependency graph from code rather than from cell order.
