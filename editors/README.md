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

The language server is `monty lsp`, and `just install` puts `monty` on your
PATH. Drop the `language-servers` line and the `[language-server.monty]` block if
you do not want diagnostics.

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
(add-to-list 'load-path "/path/to/monty/editors/emacs")
(require 'monty-mode)
```

`monty-mode.el` ships untested. Emacs was not installed on the machine that
wrote it, so the elisp is balanced and read but never loaded.

## VS Code

Link the folder into VS Code's extensions, then restart it.

```sh
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/tomhill.monty-lang
cd editors/vscode && bun install
```

A `.mt` file with `# %%` cells opens as a notebook. The extension runs `monty`, or
the command that `monty.command` names, and in a checkout of this repository it
finds `target/release/monty` by itself.

`vscode/` is a full extension, built with `bun`. The TextMate grammar in
`vscode/syntaxes/` is independent of the tree-sitter one, so both need editing
when the language gains syntax. `bun test` in `vscode/` checks that the TextMate
grammar loads and that it knows each form. It also draws each kind of notebook
output with `renderer.js` and round-trips cells through `serializer.js`.

A notebook's cells run through `monty kernel`. [Notebooks](../docs/notebook.md)
has the messages.

## The grammar

```
just grammar        # regenerate src/parser.c from grammar.js
just grammar-test   # the corpus, then every .mt file in the repo
```

`grammar-test` is the real check. Every `.mt` file in the repo already parses
under `crates/monty-syntax/src/parser.rs`, so a file that fails here is a
grammar bug.

`src/parser.c`, `src/grammar.json` and `src/node-types.json` are committed, so
installing the grammar needs a C compiler and nothing else.

`src/scanner.c` handles what the rule grammar cannot.

- A `(` or `[` extends an expression only from the same line. A zero-width
  token says that no newline lies between them. An `@` works the same way, and
  one on a fresh line opens an attribute.
- `to`, `near`, `within`, `where`, `service`, `layer`, `provide`, `needs`,
  `before`, `after` and `fails` are ordinary names. Each becomes a keyword only
  where the parser would read it as one, so `let service = 1` still parses.
- The `[` of `Map[str, num]` is told apart from an index, because
  `x as Map[str, num]` could be either.
- A `##` is documentation only where it opens its line.
- The run between quotes is one token. A rule would let the comment extra in,
  and a `#` inside a string would open a comment. The run stops at `${` and
  nowhere else, so a lone `$` stays text.
- A raw string is one token too, because a run of quotes closes it at its last
  three.

## The word lists

Vim, Emacs and TextMate cannot read the lexer, and the tree-sitter queries name
the builtins one by one. Four files therefore carry a copy of monty's
vocabulary, between `>>> generated` and `<<< generated` markers.

```
just editor-words
```

That rewrites every marked region from the lexer, the parser, the names of the
builtins and the table of methods. `crates/monty-cli/tests/editors.rs` holds the
lists, and fails when a file and the language disagree. A new builtin therefore
cannot reach the language without reaching the editors.

The words that depend on their position, such as `service` and `needs`, sit
outside the markers.
