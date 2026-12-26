# Notebooks

> Design note. Implemented in `crates/monty-cli/src/notebook` and
> `editors/vscode`.

A notebook is an ordinary `.mt` file with `# %%` lines in it. It diffs, merges
and runs like any other program, and it holds no outputs.

```sh
monty notebook analysis.mt   # edit and run it in the browser
monty export analysis.mt     # run it and write analysis.html
monty run analysis.mt        # the same file as a program
```

## The file

```monty
# %% [markdown] introduction
# # Boiling point
#
# Forbes measured both^[Published in 1857.] at 17 places.

# %% load
let forbes = Table({bp: [194.5, 194.3, 197.9], pres: [20.79, 20.79, 22.4]})

# %% spread
hist(gauss(forbes.pres.mean(), forbes.pres.sd()))
```

1. A cell runs from its marker to the next one. Code above the first marker is a
   cell too, so any program opens as a notebook.
2. A name after the marker is optional. Two cells cannot share one.
3. A text cell is Markdown in comment lines. It takes headings, paragraphs,
   lists, links, inline code and emphasis.
4. `^[a note]` sets a numbered note in the margin beside its sentence, and
   inline on a narrow screen.
5. `$x^2$` in a line and `$$ x^2 $$` on a line of its own are Typst maths. With
   `typst` installed they are typeset. Without it the source shows as written.
6. The last expression of a cell is its value, and the value is shown.

The file never holds an execution count, an output, a slider's position or a
generated id. `monty fmt` formats inside a cell and leaves the text, the order
and the gaps between cells alone.

## Order and dependencies

Monty reads each cell's syntax tree for the names it defines and the names it
uses. Types, units, services, layers and derives count as names. The checker
then reads the cells in order as one program.

1. A cell reads only from cells above it, so a notebook means the same under
   `monty run`. A name defined below is an error that says which cell has it.
2. One cell defines a name.
3. A cell cannot change a value that another cell made. The check follows a
   second name for the value and a function that changes its argument.
4. Running a cell first runs whatever it needs that is out of date.
5. Editing a cell marks it and everything below that depends on it as stale. A
   stale output stays on the page and says so. Undo the edit and it is current
   again.
6. A cell under one that failed is blocked, and names the cell to mend.

`monty lint` reports a break of rules 2 and 3, two cells with one name, and a
cell that does not parse alone.

A cell's identity is a hash of what it computes and of the identities it depends
on. It gives the cell its random seed. Renaming a cell, adding a comment or
editing an unrelated cell therefore leaves its samples as they were.
[Cell identity](proposals/identity.md) has the definition.

A run keeps the values of cells that are up to date, and runs only the rest. A
cell that reaches a file, a model or another service runs again whenever it is
asked to, since its answer may have moved.

## Sliders

```monty
# %% controls
let cutoff = slider(0, 1, value: 0.8, step: 0.05, label: "Confidence")

# %% kept
scores.filter(fn(s) => s.p > cutoff)
```

A slider is a number. Under `monty run` it is its `value`, and on the page it is
wherever you left it. Moving it runs the cells that depend on it, except those
that reach outside the program. Those turn stale and wait for you, so dragging a
slider never sends a stream of questions to a model. The position is not saved.
Edit `value` to keep one.

## What a value shows

Every value has the text that `print` would give. Some have more.

| Value | Shown as |
|---|---|
| `Dist` | Mean, spread and quantiles, with a histogram, box plot and density, or bars when it takes few values |
| `hist(d)`, `boxplot(d)`, `density(d)` | The same, opened at that drawing |
| `Table`, `Column`, a list of alike records | A table with numbers lined up, up to 200 rows and a count of the rest |
| A chart from `plot` | The chart, in the page's light or dark colours |
| A fitted model or test from `stats` | Its fields as a table, with its terms as a table inside |
| A fit from `fit`, a posterior from `infer` | What went wrong first, then a table of the parameters |
| `Image`, a list of them | The picture, or a gallery |
| Regions of one picture | The whole picture with a box, label and evidence for each |
| Audio, video | A player |
| Clips of one recording | One player, with a button that jumps to each clip |
| A transcript | A player with its words, each a jump to when it was said |
| Colours | Swatches |

A calibrated detector's evidence reads as a percentage. A score that only ranks
hits reads as `score 0.41`, since a percentage would claim more than the model
did. Below its outputs a cell names each model it asked, and whether the answer
came from the cache.

Showing a value never runs a model or changes the value.

## The browser

`monty notebook` serves one page on `127.0.0.1` and opens it. `--port` picks the
port and `--no-browser` only prints the address.

| Key | Action |
|---|---|
| shift+enter | Run the cell |
| cmd+s | Save |
| cmd+j | Open the terminal |
| escape | Leave the cell |

Click a cell's name to change it, and double-click text to edit it. The terminal
evaluates against the notebook's values and leaves them as they were. Stop ends
the running cell and keeps every other value.

The page loads nothing from the network. The server holds to these rules.

1. It binds to loopback, checks `Host` and `Origin`, and refuses a request
   without the session's token.
2. A picture or recording has an opaque handle. The page never sees a path and
   cannot ask for one.
3. A save changes only the lines of the cells you edited, keeps the file's line
   endings, and replaces the file in one step.
4. When the file has changed on disk, the save is refused and the page offers to
   reload.
5. A file with Git's conflict markers is neither run nor saved.

## Export

`monty export` runs the notebook from nothing and writes one HTML page with its
pictures and recordings inside. The page reads with scripts off. A notebook with
a cell that fails writes no page, and the command exits with an error.

The page is a build product. Leave it out of Git and let CI make it.

## VS Code

A `.mt` file with cells opens as a native notebook. **Open as Text**
switches back, and `monty.notebook.autoOpen` turns the switch off. A plain
program opens as text.

The extension runs `monty kernel <file>`, one process for each notebook. They
speak JSON, one message to a line. The editor sends its own text with each
request, so an unsaved cell runs as written.

```json
{"id": 1, "method": "run", "params": {"source": "...", "cells": [2]}}
```

| Method | Does |
|---|---|
| `notebook` | Takes the source and replies with every cell's state |
| `run` | Runs cells and what they need, with an event as each one settles |
| `input` | Moves a slider |
| `interrupt` | Stops the running cell and keeps the session |
| `shutdown` | Ends the process |

A cell's outputs are bundles that go by MIME type, with `text/plain` always
among them. The renderer draws the rest in the editor's colours. Media comes
from the kernel's own loopback server, so a video seeks without being copied
into the notebook.

## Left out

- Results are not kept on disk. Reopening a notebook shows no outputs until it
  runs. Answers from models are cached, so a second run is quick.
- `slider` is the only input. A choice or a date is a `let` that you edit.
- Selecting part of a chart, a picture or a recording gives no value back.
- There is no Jupyter kernel and no `.ipynb` reader.

## Sources

The dependency graph and stale marking follow
[marimo](https://docs.marimo.io/guides/reactivity/). Inputs that are plain values
follow [Observable](https://observablehq.com/documentation/inputs/overview).
