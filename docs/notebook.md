# A Git-first Monty notebook

> Design note. Implemented.

> A notebook is an ordinary monty file. Git readability and reproducible
> execution come before a pixel-perfect UI session.

## Decision

Monty should have a rich notebook environment, but the notebook must remain a
normal Monty source file. Git readability, ordinary text-editor compatibility,
and reproducible execution take priority over storing a pixel-perfect UI
session.

The same runtime presentation protocol should serve:

- `monty repl`
- the Monty notebook
- the VS Code extension
- static HTML export
- a future Jupyter kernel

The notebook is not a separate dialect and its file is not a JSON container.

## Language-level presentation

Every Monty value has a canonical text presentation. Evaluating a trailing
expression displays that presentation automatically:

```monty
{ok: true, name: "car", time: 90s}
# {ok: true, name: "car", time: 1m30s}
```

Users never call `pretty()` or another representation function to get normal
output. `pretty()` is currently a private implementation detail of the
Python-hosted runtime, not part of Monty syntax or its public API. A host
implementation still has to invoke Monty's presenter rather than its own
language's `str` or `repr`, because Python's representation of a boolean is
`True` while Monty's is `true`.

Rich frontends generalize this rule. A value can offer plaintext plus semantic
representations for distributions, images, regions, audio, video, clips, and
transcripts. The frontend chooses the richest representation it supports;
plaintext is always available.

Presentation is pure. Inspecting a value does not run a model, alter the value,
or print as a side effect. `hist(d)`, `boxplot(d)`, and `density(d)` return
displayable view values rather than printing immediately.

## Source format

A notebook is a `.monty` file divided by comment markers:

```monty
# %% [markdown] introduction
# # Driveway traffic
#
# Find the intervals in which a car appears.

# %% load-video
let driveway = video("assets/driveway.mp4")[10s:45s]
driveway

# %% detect-cars
let cars = driveway.find("car", every: 2s)
cars
```

The format has a few deliberate properties:

1. Removing the notebook UI leaves a valid Monty program.
2. `monty run`, `monty lint`, and `monty fmt` operate on the same file.
3. A code review shows Monty and prose, not serialized editor state.
4. Cell names such as `load-video` are human-readable anchors.
5. Cell names are optional, but when present they must be unique in the file.
6. Markdown is stored as comments, so it remains readable in any editor.
7. Source order is program order and narrative order.

Unlike Observable, the notebook should not permit a cell to use a name that is
defined only by a later cell. Requiring definitions before use means the
notebook behaves the same under `monty run`, in CI, and in the interactive
editor. The dependency graph controls invalidation, not an alternative
execution meaning.

The formatter must understand cell boundaries. It may format code within a
cell, but must not reorder cells, rewrite untouched prose, generate cell IDs,
or serialize the entire file because one cell changed.

### Cell identity

Opaque UUIDs should not be required in committed source.

A cell's identity is a hash of its formatted source and of the identities of
the cells it depends on, so a rename, a comment or a move of an unrelated
cell changes nothing, and an edit changes exactly the cell and its
dependents. [`docs/proposals/identity.md`](proposals/identity.md) defines the hash, the seed it
gives each cell, and the result cache it keys. Names stay the human-readable
anchor for the UI and for export messages, and duplicate names are a lint
error. Local editor state may use generated IDs in an ignored sidecar
directory.

## Text cells

A text cell is Markdown in comment lines. Beyond headings, paragraphs,
links, inline code, emphasis and lists, two things the plain file carries
that a Jupyter cell does not:

- `^[a note]` anywhere in a paragraph sets a numbered side note in the
  right margin beside the sentence, the way Tufte sets them, and inline on
  a narrow screen. In the file it is exactly that text, so it reads in an
  editor too.
- `$x^2$` inline and `$$ ... $$` on a line of its own are Typst maths. The
  notebook server compiles each to an SVG with the installed `typst` and
  the page and the export embed it. Without `typst` the source shows as
  written.

## What is committed

The source file contains only:

- Monty code
- Markdown comments
- meaningful cell names
- explicit, semantic presentation directives if Monty later needs them

The source file does not contain:

- execution counts
- rendered HTML
- base64 images or video
- output values
- timestamps
- cache hits
- selected tabs
- zoom positions
- video playback position
- transient slider values
- opaque widget IDs
- drag-and-drop layout coordinates

Outputs and session state belong in an ignored local directory. When a rendered
artifact must be reviewed or published, it should be generated explicitly:

```sh
monty export analysis.monty
```

An HTML export is a build artifact, not the source of truth. CI can publish it
as a pull-request artifact without adding output churn to the code diff.

Small expected values used as regression tests are different: they should be
ordinary Monty assertions or explicit snapshot files reviewed like any other
test data.

## File and asset behavior

Media paths in notebooks are project-relative:

```monty
let clip = video("assets/driveway.mp4")
```

Dragging a file into the notebook should:

1. copy it to a visible project directory chosen by the user, such as
   `assets/`;
2. insert an ordinary `image`, `audio`, or `video` expression;
3. show the pending source and file changes before committing them.

The notebook must not replace files with cloud attachment IDs or copy private
media to a hosted service. Large assets can use Git LFS or remain deliberately
untracked according to the project's policy; that decision stays visible in
Git rather than being hidden in notebook metadata.

## Safe external editing

The file on disk is the source of truth. The notebook must coexist with VS Code,
Neovim, Git operations, formatters, and coding agents.

- Save by applying a minimal patch to the edited cell, not by regenerating the
  document.
- Check the file hash before writing; never overwrite unseen external edits.
- Reload clean external changes while preserving the active cell where
  possible.
- If Git conflict markers are present, stop automatic parsing and saving until
  the conflict is resolved.
- Use atomic writes.
- Preserve line endings and untouched text.
- Show source-level conflicts rather than inventing a notebook-specific merge
  UI or hidden resolution.

These rules matter as much as the visual design. A notebook that stores plain
text but rewrites the whole file on each save is not Git-friendly in practice.

## Execution and dependency model

Monty can statically derive each cell's definitions and references from its
AST. The notebook builds a directed dependency graph while preserving source
order.

Rules:

1. A global name has one defining cell.
2. Removing a cell removes its definitions from the live environment.
3. Changing a cell invalidates its transitive dependents.
4. Invalid output is visibly marked stale; stale output is never presented as
   current.
5. Running a stale cell first runs any stale ancestors it needs.
6. Circular dependencies are errors.
7. Cross-cell mutation should be rejected in notebook mode. A cell should
   export values with `let`, not mutate another cell's state.
8. Running the whole notebook from a clean process must produce the same
   dependency state as the interactive session.

### Expensive media work

Monty should borrow marimo's lazy execution mode rather than automatically
rerunning every descendant:

- Editing an upstream cell marks descendants stale.
- Cheap, pure cells may be eligible for automatic execution later.
- Model calls, media decoding, file writes, and other effectful work require an
  explicit run by default.
- "Run all stale" is one visible action.
- Existing content-addressed model caching prevents repeated inference when
  inputs and provider configuration are unchanged.
- In-flight work is cancellable and invalidation cancels obsolete work.
- A result indicates whether it was computed, loaded from cache, or is stale.

The runtime will eventually need effect and cost metadata to make this policy
principled. The notebook should not guess cost from function names.

Stochastic cells also need deterministic behavior. A notebook run should seed
each cell from its content-addressed identity, or record an explicit user
seed, so that neither execution order nor an unrelated edit changes a
distribution's sample vector. See [`docs/proposals/identity.md`](proposals/identity.md).

## Interactivity

The central lesson from marimo and Observable is that controls should produce
values in the dependency graph, not invoke arbitrary callbacks.

### Inputs are values

A proposed Monty input:

```monty
# %% controls
let cutoff = slider(0, 1, value: 0.8, label: "Confidence")

# %% filtered-results
let certain = cars.at(cutoff)
certain
```

In a notebook, moving the slider updates `cutoff` and invalidates cells that
reference it. Under `monty run`, `cutoff` evaluates to its source-controlled
default, `0.8`. This keeps the file executable without a frontend.

The committed source stores the default, not the last value someone happened
to select. A "Set current value as default" action makes an ordinary one-line
source edit that can be reviewed in Git.

Controls should include numbers, ranges, toggles, choices, text, dates, files,
buttons, and forms. Forms and submit buttons are important for expensive media
operations: several controls can change without triggering work until the user
submits them.

High-frequency controls and selections support debouncing. Scrubbing a slider
should not issue dozens of model requests.

### Distinguish inspection from program state

Most rich-view interaction is local presentation state:

- zooming an image
- seeking a video
- switching from density to histogram
- expanding provenance
- hovering a point
- temporarily hiding a region

These actions must not rerun code or modify the source.

An interaction affects computation only when the program explicitly binds it
as a value. Examples include a selected time range, selected regions, or rows
brushed in a plot.

This separation prevents innocent exploration from silently changing the
analysis.

### Selections flow back as typed data

Monty should borrow marimo's reactive plot selections and Observable's
`viewof` idea:

- Brushing a distribution can produce a typed numeric range.
- Selecting image boxes can produce `list[Region]`.
- Selecting a video interval can produce a `Clip`.
- Selecting transcript words can produce a time range or transcript slice.
- Selecting table rows can produce a typed list of records.

Downstream cells reference the selection value normally. No event-listener API
is required.

Selections that are only exploratory remain transient. A user can choose
"Promote to code" to insert a deterministic Monty expression representing the
selection. This borrows an especially useful marimo idea: interactive
dataframe transformations can generate code. For Git-first work, a meaningful
interaction should be convertible into reviewable source.

### Streaming and cleanup

Observable's implicit handling of promises, generators, and invalidation is
valuable for media work. Monty should eventually expose a task protocol that
can:

- stream progress and partial results;
- update one output in place;
- cancel obsolete inference;
- release decoders, subprocesses, and temporary artifacts on invalidation;
- distinguish a final value from progress events.

This belongs below the notebook UI so the REPL and other clients can use it.

## Rich media interactions

Monty's native values suggest interactions that generic notebooks cannot infer:

- `Image`: zoom, pan, pixel coordinates, crop selection.
- `list[Region]`: linked overlay and result table; hover either side to
  highlight the other.
- `Audio`: waveform, transcript, and selectable time range.
- `Video`: player, frame strip, transcript, and event timeline.
- `list[Clip]`: intervals on the parent video's timeline.
- `Dist[T]`: histogram, density, intervals, samples, and provenance.
- `list[Image]`: virtualized gallery rather than a large textual list.

Direct manipulation should yield existing Monty types wherever possible. A
selected video interval is a `Clip`, not an untyped JavaScript object.

## Frontends

### Local browser notebook

`monty notebook analysis.monty` starts a loopback-only server and opens the
media-native editor. It uses the same source format, dependency engine, and
render bundles as the REPL and static exporter.

The local server requires an unguessable session token. It exposes media
through opaque, content-addressed artifact handles, supports HTTP range requests
for audio and video, and does not expose arbitrary local paths to browser code.
Code and Markdown edits are revision-checked and atomically applied to the
smallest affected source spans.

### VS Code integration

The VS Code extension opens a `.monty` file that contains `# %%` cells as a
native notebook, through the VS Code Notebook API. A plain script without cell
markers opens as text, and **Monty: Open as Notebook** and **Monty: Open as
Text** switch either way. `monty.notebook.autoOpen` turns the automatic switch
off.

The serializer is the cell format above and nothing more. Cell names live in
the `# %%` marker, Markdown cells are comment lines, and a leading code cell
with no marker stays unmarked so a script survives a round trip byte for byte.
Outputs never go into the file. The formatter strips trailing blank
lines from code cells, so the serializer writes the same layout and a save
after `monty fmt` produces no diff.

Execution goes through `monty kernel <file>`, one process per open notebook,
speaking JSON lines over stdio. The editor sends its in-memory source with
every request, so unsaved cells run as written. Running a cell runs its
dependency closure in a fresh interpreter, and every cell in that closure
shows an execution count and timing. Media outputs stream from the kernel's
loopback artifact server with range requests, so video seeks without the
notebook embedding files.

Outputs use the same render bundles as the browser notebook and the HTML
export. A notebook renderer draws distributions, images with region overlays,
audio, video, transcripts, galleries, sliders and provenance chips with the
editor's theme colours. Moving a slider sends its value back to the kernel,
which reruns the pure descendants in place.

Editing a cell after it ran marks it and its dependents **stale** in the cell
status bar, derived from the dependency graph the kernel reported. The
language server checks a notebook's code cells as one program in cell order,
so a name defined in an earlier cell has a type in a later one, and
go-to-definition jumps between cells.

### Compatibility: Jupyter

A Jupyter kernel can translate Monty render bundles into Jupyter MIME bundles.
This gives users an established ecosystem, but `.ipynb` is not Monty's
canonical storage format and Jupyter's execution semantics do not define
Monty's notebook semantics.

## Features to borrow

### From marimo

- Plain source files that work with Git and ordinary tooling.
- A statically derived cell dependency graph.
- No variables lingering after their defining cell is deleted.
- UI values that rerun only dependent cells.
- Lazy/stale execution for expensive notebooks.
- Debounced plot selections.
- Forms and run buttons to gate expensive work.
- Plot and table selections flowing back into the language.
- Interactive transformations that can generate source code.
- The same notebook running as a script or an app.

### From Observable

- Cells as a reactive dataflow graph.
- Inputs with values that require no event-listener callbacks.
- Rich, lightweight default inspectors.
- Implicit display of a cell's final value.
- File attachments as explicit program inputs.
- Interactive plot pointers, tooltips, and selections.
- Async values, streaming generators, and invalidation cleanup.
- Embeddable individual outputs.
- Declarative, composable visualization.

Observable Framework contributes another important Git-first lesson: source,
components, data loaders, and assets can all remain ordinary project files,
while generated data snapshots and the rendered site remain build artifacts.

## Implementation status

The first implementation includes:

1. a frontend-independent render bundle with canonical plaintext;
2. pure distribution views (`hist`, `boxplot`, and `density`);
3. semantic distribution, image, region, audio, video, transcript, gallery, and
   input representations;
4. tokenized artifact handles, HTTP range requests, and computed/cache
   provenance;
5. `# %%` code and Markdown cells in normal `.monty` source;
6. AST-derived definitions, references, effects, and dependencies;
7. clean deterministic execution, visible ready/stale/error/blocked state, and
   conservative automatic reruns for pure slider dependents;
8. cell-aware `monty fmt` and notebook rules in `monty lint`;
9. revision-checked minimal saves that preserve line endings and reject Git
   conflicts or unseen external edits;
10. the local browser editor, static self-contained HTML export, and VS Code
    commands that launch both;
11. a native VS Code notebook: serializer, stdio kernel, output renderer,
    stale tracking and notebook-aware language features;
12. editing in the browser: highlighted code editors with the language's
    own word lists, shift+enter to run a cell and cmd+s to save, cells
    renamed from the margin, cells of either kind added between any two
    or deleted, markdown with links, inline code, emphasis and lists, a
    contents panel built from the headings, side notes and Typst maths in
    text cells, a run that streams each cell as it settles with a clock in
    the status bar, and a terminal (cmd+j) that evaluates against the
    notebook's values with completion and leaves them untouched.

Typed plot/media selections, additional input types and forms, streaming task
cancellation, and a Jupyter kernel remain protocol-level extensions. They should build on the same source and render-bundle rules rather
than adding another notebook dialect.

## Research references

- [marimo FAQ](https://docs.marimo.io/faq/)
- [marimo interactive elements](https://docs.marimo.io/guides/interactivity/)
- [marimo reactive plots](https://docs.marimo.io/guides/working_with_data/plotting/)
- [marimo runtime configuration](https://docs.marimo.io/guides/configuration/runtime_configuration/)
- [Observable Inputs](https://observablehq.com/documentation/inputs/overview)
- [Observable JavaScript dataflow](https://observablehq.com/documentation/cells/observable-javascript)
- [Observable file attachments](https://observablehq.com/documentation/data/files/file-attachments)
- [Observable Framework](https://observablehq.com/framework/)
- [VS Code Notebook API](https://code.visualstudio.com/api/extension-guides/notebook)
