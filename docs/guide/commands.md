---
title: Commands
summary: Running, checking and exploring from a terminal.
order: 11
---

`monty --help` lists every command.

## Run a program

```text
monty run orders.mt
monty -e 'mean(20 to 40)'
echo 'p(gauss(10, 2) > 12)' | monty -
```

The last value of a program is printed without a `print`. A file that starts with
`#!/usr/bin/env monty` can be run as a command of its own.

With `-e`, with `-` and in the REPL, a package imports itself when you name it, so
`monty -e 'sys.cwd()'` needs no `use`. A file writes its imports down.

`MONTY_SAMPLES` sets how many samples each distribution carries, and it is 2000
unless you say. `NO_COLOR` turns colour off.

## The REPL

`monty` with no arguments starts it. An entry that ends inside a bracket or a
string carries on to the next line.

| Key | What it does |
|---|---|
| Enter | Runs a finished entry |
| Alt-Enter, Ctrl-J | Starts a new line at any point |
| Tab | Indents, or completes a name |
| Shift-Tab | Takes one indent back |
| Ctrl-C | Drops the entry and keeps your names |
| Ctrl-D | Leaves |

An earlier entry comes back whole, however many lines it has.

## Check and format

```text
monty lint
monty fmt
monty test
```

Each works on every `.mt` file below the current directory, or on the paths you
give. `lint` never runs the program. `fmt` has one style and no options.
`lint --json` gives the findings as data.

## Notebooks

A notebook is a `.mt` file with `# %%` between its cells. It holds no output, so
it can be reviewed like any other code.

```text
monty notebook analysis.mt
monty export analysis.mt
```

A cell runs again when something it depends on changes. A cell that asks a model
waits until you run it. `export` writes one HTML file that needs no server.

## Look something up

```text
monty guide fit
monty doc stats
monty new survey
```

`guide` prints a card of examples on a topic, `doc` prints what a file or a
package offers, and `new` starts a project.

## Editors and coding agents

`monty lsp` is the language server, and `editors/` in the repository has set-ups
for VS Code, Helix, Vim and Emacs.

`monty mcp` serves an agent. It checks code, reads the guide and runs programs.
`monty mentat` answers questions about a program without running it, such as what
fits a gap or what an edit would break. `monty session` keeps names alive between
calls, with JSON lines on standard input and output.
