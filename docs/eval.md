# Inline evaluation

> Design note. Implemented.

> One process, one answer. The trailing value prints itself, a bare
> package name imports itself, and nothing needs a file.

Language models probe systems with inline code, `python3 -c` for a value,
a heredoc for a script. The costs are boilerplate (imports, `print`),
quoting, and long tracebacks. Monty is already cheaper per answer, the
trailing expression displays canonically, errors are one line with a
fix-it, and the checker reports everything before anything runs. This
note adds the missing entry points and the import sugar that makes them
one-liners.

```sh
monty -e 'mean(20 to 40)'
monty -e 'sys.md5("abc")'
echo 'let d = gauss(10, 2)
p(d > 12)' | monty -
```

## What the neighbours do

Three tools shaped this design.

- Bun auto-installs every imported package on the fly into a global cache
  when a script runs, so `bun run` needs no install step and no
  `node_modules`. The import line itself is the dependency declaration.
- uv reads a PEP 723 metadata block inside a script, builds an isolated
  environment and runs it, from a file, a URL or stdin. The dependencies
  live in the file, and `uv lock --script` can pin them beside it.
- Cargo's `-Zscript` accepts a single `.rs` file with a TOML manifest in
  its frontmatter, so `cargo file.rs` and a `#!` line work. The manifest
  lives in the file.

The split is between ephemeral and durable code. Bun optimises the run
you did not prepare for. uv and cargo keep durable scripts
self-describing, the dependencies written in the file they belong to.

## Monty's position

Monty has no registry and no network. Packages are directories on a
search path, so bun's trick collapses to resolution.

1. In `monty -e`, `monty -` and the REPL, a bare unknown name that
   resolves as a package on the search path imports itself. `sys.cwd()`
   just works. This is `modules.autouse`, a scan of the program's free
   names against `modules.resolve`.
2. A file keeps its imports explicit, `use "spec" as alias`, the cargo
   and uv position. A reviewed program says what it depends on.
3. A `#!/usr/bin/env monty` first line is already a comment, so a `.mt`
   file is its own command with no new syntax.
4. Should packages ever arrive from a registry, the file form grows a
   frontmatter in the uv and cargo style, and eval stays local-only.
   Nothing fetches during evaluation.

## Rules

1. Eval SHOULD print exactly the trailing value's canonical presentation
   and nothing else, so the output is parseable by eye and by machine.
2. Auto-import SHOULD exist only in ephemeral code. `monty run` and
   `monty lint` never guess.
3. Auto-import SHOULD NOT touch the network, now or later.
4. Errors SHOULD land on stderr with exit 1, one rendered line per
   diagnostic, no traceback.

## The rest of the toolkit

The follow-on pieces landed with this note.

- `monty session` holds one interpreter per named session and speaks JSON
  lines over stdio, so a probe builds on the last one. `monty mcp` serves
  the same store as an MCP tool, `monty_eval(code, session)`, registered
  with `claude mcp add monty -- monty mcp`. The Rust binary has it built in,
  and the Python toolchain needs `uv sync --extra mcp`.
- The `sys` package reads the machine, `sys.env("HOME") ?? "/root"`,
  `sys.cwd()`, `sys.write(path, text)` and `sys.sh("git status")`
  returning `{out, err, code}`. All of it counts as effectful in a
  notebook.
- Strings can grep. `s.matches("^error")`, `s.search("[0-9]+")` giving
  `str?`, and literal `s.replace(from, to)`.
- `monty lint --json` prints findings as one JSON array for agent loops.

## Sources

- Bun, [Auto-install](https://bun.com/docs/runtime/auto-install). Imports
  as dependency declarations, a global cache, no install step.
- uv, [Running scripts](https://docs.astral.sh/uv/guides/scripts/), and
  [PEP 723](https://peps.python.org/pep-0723/). Inline script metadata,
  stdin runs, script locking.
- Rust,
  [RFC 3424, cargo script](https://rust-lang.github.io/rfcs/3424-cargo-script.html).
  A single file with an embedded manifest and a `#!` line.
