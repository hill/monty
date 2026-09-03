# Editor support

| Editor | Highlighting | Indent | Textobjects | Language server |
| --- | --- | --- | --- | --- |
| VS Code | TextMate | yes | no | yes |
| Helix | tree-sitter | yes | yes | yes |
| Vim, Neovim | regex | brace only | no | through a client |
| Emacs | regex | brace only | no | through a client |

Helix is the only one of the four that reads the tree-sitter grammar. Vim and
Emacs carry their own regex modes and need no compiler.

## Helix

```
just helix
```

That builds `editors/tree-sitter-monty` into `~/.config/helix/runtime/grammars/monty.so`
and links the queries. The grammar tracks the checkout, so `just grammar`
after a grammar edit followed by `just helix` is enough to see the change.

Then copy `helix/languages.toml` into `~/.config/helix/languages.toml`. Check
it with `hx --health monty`, which should report a parser and three query sets.

`monty-lsp` comes from `just install` at the repo root. Drop the
`language-servers` line and the `[language-server.monty-lsp]` block if you do
not want diagnostics.

The `[[grammar]]` entry in that file points at GitHub, which is what a machine
without this checkout needs. `just helix` overwrites whatever it builds, so
keeping both costs nothing.

## Vim and Neovim

```
mkdir -p ~/.vim/pack/monty/start
ln -s "$PWD/editors/vim" ~/.vim/pack/monty/start/monty
```

Neovim reads `~/.config/nvim/pack/...` instead. Either way `*.mt` picks up the
filetype, the syntax and two-space indentation.

Neovim can run the tree-sitter grammar as well, through `nvim-treesitter`. The
capture names in `queries/highlights.scm` follow Helix, and Neovim spells eight
of them differently.

| Helix | Neovim |
| --- | --- |
| `@keyword.control.conditional` | `@keyword.conditional` |
| `@keyword.control.repeat` | `@keyword.repeat` |
| `@keyword.control.return` | `@keyword.return` |
| `@keyword.control.import` | `@keyword.import` |
| `@variable.other.member` | `@property` |
| `@function.method` | `@function.method.call` |
| `@constant.builtin.boolean` | `@boolean` |
| `@comment.block.documentation` | `@comment.documentation` |

Neovim falls back to the parent scope when a name is unknown, so the file
works unedited and those eight lines are the only ones that lose precision.

## Emacs

```elisp
(add-to-list 'load-path "/path/to/rich-media-pl/editors/emacs")
(require 'monty-mode)
```

`monty-mode.el` ships untested. Emacs was not installed on the machine that
wrote it, so the elisp is balanced and read but never loaded.

## VS Code

`vscode/` is a full extension, built with `bun`. The TextMate grammar in
`vscode/syntaxes/` is independent of the tree-sitter one, so both need editing
when the language gains syntax.

## The grammar

```
just grammar        # regenerate src/parser.c from grammar.js
just grammar-test   # the corpus, then every .mt file in the repo
```

`grammar-test` is the real check. Every `.mt` file in the repo already parses
under `monty/parser.py`, so a file that fails here is a grammar bug.

`src/parser.c`, `src/grammar.json` and `src/node-types.json` are committed, so
installing the grammar needs a C compiler and nothing else.

`src/scanner.c` handles two things the rule grammar cannot. It emits a
zero-width token that says no newline separates an expression from the `(` or
`[` behind it, which is how `monty/parser.py` refuses a call that opens on a
later line. It also reads the run between quotes, because a rule would let the
comment extra in and a `#` inside a string would open a comment. That run stops
at `${` and nowhere else, so a lone `$` stays text.

## The word lists

Vim, Emacs and TextMate cannot read the lexer, and the tree-sitter queries name
the builtins one by one. Four files therefore carry a copy of monty's
vocabulary, between `>>> generated` and `<<< generated` markers.

```
uv run python scripts/build_editor_words.py
```

That rewrites every marked region from `monty/lexer.py`, `monty/parser.py`,
`monty/check.py`, `monty/ffi.py` and `monty/signatures.py`.
`tests/test_editors.py` fails when a file and the script disagree, so a new
builtin cannot reach the language without reaching the editors.
