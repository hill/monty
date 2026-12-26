# Editor support

| Editor | Highlighting | Indent | Textobjects | Language server |
| --- | --- | --- | --- | --- |
| VS Code | TextMate | yes | no | yes |
| Helix | tree-sitter | yes | yes | yes |
| Vim, Neovim | regex | brace only | no | through a client |
| Emacs | regex | brace only | no | through a client |

Of these four editors, only Helix uses the tree-sitter grammar directly. Vim
and Emacs provide their own regex-based syntax modes and do not require a
compiled parser.

## Helix

```
just helix
```

This command compiles `editors/tree-sitter-monty` into
`~/.config/helix/runtime/grammars/monty.so` and links the query files. Because
the installed grammar points to your local checkout, run `just grammar` followed
by `just helix` whenever you change the grammar.

Next, copy `helix/languages.toml` into `~/.config/helix/languages.toml`. Run
`hx --health monty` to verify the setup; Helix should report one parser and
three query sets.

The language server command is `monty lsp`, and `just install` places `monty` on
your `PATH`. If you do not want live diagnostics, remove the
`language-servers` line and the `[language-server.monty]` block from
`languages.toml`.

The `[[grammar]]` entry in `helix/languages.toml` points to GitHub for users
who do not have a local checkout of this repository. Because `just helix`
overwrites the built grammar anyway, keeping both entries causes no conflict.

## Vim and Neovim

```
mkdir -p ~/.vim/pack/monty/start
ln -s "$PWD/editors/vim" ~/.vim/pack/monty/start/monty
```

Neovim uses `~/.config/nvim/pack/...` instead. In both editors, `*.mt` files
receive filetype detection, syntax highlighting and two-space indentation.

Neovim can also use the tree-sitter grammar through `nvim-treesitter`. The
capture names in `queries/highlights.scm` follow Helix conventions, and Neovim
uses different names for eight of them:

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

Because Neovim falls back to the parent scope for unrecognised capture names,
the file works without edits. Only those eight highlights lose some specificity.

## Emacs

```elisp
(add-to-list 'load-path "/path/to/monty/editors/emacs")
(require 'monty-mode)
```

`monty-mode.el` is untested. Emacs was not installed when the file was written,
and although the elisp parentheses are balanced and the code was reviewed by
hand, it has never been loaded in Emacs.

## VS Code

Symlink the folder into your VS Code extensions directory, then restart VS Code:

```sh
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/tomhill.monty-lang
cd editors/vscode && bun install
```

Any `.mt` file that contains `# %%` cells opens as a notebook. The extension
runs `monty` (or the command configured in `monty.command`). Inside a checkout
of this repository, it automatically locates `target/release/monty`.

The `vscode/` directory contains a full extension that is built with `bun`. The
TextMate grammar in `vscode/syntaxes/` is separate from the tree-sitter
grammar. When you add new syntax to the language, update both grammars.
Running `bun test` inside `vscode/` verifies that the TextMate grammar loads
and recognises each language form. It also tests rendering each notebook output
type with `renderer.js` and round-tripping cells through `serializer.js`.

Notebook cells execute through `monty kernel`. See
[Notebooks](../docs/notebook.md) for the protocol messages.

## The grammar

```
just grammar        # regenerate src/parser.c from grammar.js
just grammar-test   # the corpus, then every .mt file in the repo
```

`grammar-test` is the main correctness check. Every `.mt` file in the
repository already parses with `crates/monty-syntax/src/parser.rs`. Any file
that fails `grammar-test` indicates a bug in the tree-sitter grammar.

Because `src/parser.c`, `src/grammar.json` and `src/node-types.json` are
committed to the repository, installing the grammar requires only a C compiler.

`src/scanner.c` handles syntax rules that the main grammar cannot express
directly:

- A `(` or `[` continues an expression only when it appears on the same line.
  The scanner emits a zero-width token to confirm that no newline separates
  them. It handles `@` in the same way, because an `@` at the start of a new
  line begins an attribute.
- `to`, `near`, `within`, `where`, `service`, `layer`, `provide`, `needs`,
  `before`, `after` and `fails` are ordinary identifiers. The parser treats
  each one as a keyword only in positions where the grammar expects it. As a
  result, code such as `let service = 1` remains valid.
- The `[` in `Map[str, num]` is distinguished from an index bracket, because an
  expression such as `x as Map[str, num]` could otherwise be parsed either way.
- A `##` starts a doc comment only when it appears at the start of a line.
- The text inside string quotes is scanned as a single token. If it were split
  across grammar rules, the comment extra rule could match `#` inside a string.
  Scanning stops only at `${`, ensuring that a lone `$` remains ordinary text.
- A raw string is also scanned as a single token, because a sequence of quotes
  closes the string at its final three quotes.

## The word lists

Vim, Emacs and TextMate cannot read the Monty lexer, and the tree-sitter
queries list each built-in name explicitly. Four editor files therefore store
a copy of Monty's vocabulary between `>>> generated` and `<<< generated`
markers.

```
just editor-words
```

This command regenerates every marked region from the lexer, the parser, the
list of built-ins and the method table. `crates/monty-cli/tests/editors.rs`
checks those lists and fails if an editor file falls out of sync with the
language. That prevents a new built-in from being added without updating the
editor files.

Contextual keywords such as `service` and `needs` remain outside the generated
markers.
