# Doc comments and modules

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. The doc-comment half is implemented, with the notes at the
> end. The modules half is superseded by `packages.md`.

> A doc comment makes three checkable claims: a summary, references, and
> examples. Any other prose belongs in a contract or a commit message.

Monty originally had only `#` line comments, which the lexer discards
(`monty/lexer.py:120-130`). It had no block comments, no doc comments, and no
imports; each file was a standalone program. This note introduces doc comments
that the checker validates alongside a minimal module proposal. It also keeps
block comments out of the language intentionally.

```monty
## Count the people in one frame of [street].
##
## The result is a distribution because detection is uncertain, so
## branch with [@] or take the [mean].
##
##   crowd(frame)  #=> dist(mean 3.2, sd 0.9)
fn crowd(frame: Image) -> Dist[num] {
  return frame.count("person")
}
```

## The doc comment

`##` starts a doc comment line. A contiguous run of `##` lines forms one doc
block, and it must appear directly before a `let`, `fn`, or `type`
declaration. A floating doc block triggers a lint error. Requiring attachment
keeps every piece of documentation tied to the item that it describes. Dart uses
`///` above `//`; in a language that uses `#` for comments, the equivalent pair
is `##` above `#`.

Doc blocks use Markdown. The first line serves as the summary and should fit
comfortably inside an editor hover. The language server displays the full doc
block on hover and shows the summary line as completion detail alongside the
type. `monty doc` renders a file's public names into documentation using only
the source file as input.

Ordinary `#` comments remain unchanged: free-form text that the tools ignore.

## References are checked

Following Dart's convention, `[name]` inside a doc block is a symbol reference.
The checker resolves each reference against names in scope, builtins, methods,
and declared types. An unresolved reference causes a lint error:

```text
error (line 4): doc reference [mena] is unknown
  try: [mean]
```

This check prevents stale documentation. A doc comment that mentions a renamed
or deleted symbol cannot pass `monty lint`. Renaming a function immediately
flags every doc comment that still names the old identifier—a safety check that
plain comments cannot provide.

## Examples are tests

An indented line inside a doc block that contains `#=>` is a doctest.
`monty test` evaluates the expression and compares its canonical display text
against the expected text (the same format that the REPL prints). To keep the
expected output deterministic, Monty seeds distribution output from the
doctest's content hash, matching the rule that notebook cells already use.

```monty
##   mean(2 to 4)  #=> 2.94
```

Python, Rust, and Elixir all learned the same lesson: runnable examples cannot
quietly go stale. When an example breaks, it fails loudly instead of teaching
the next reader something false. Doctests that call models use the cache like
any other test, and a doctest on an effectful function counts as effectful for
the notebook.

## No block comments

Block comments serve two purposes: writing long prose and temporarily disabling
code. Long prose belongs in a doc block or a Markdown cell. Disabling code with
block comments is worth refusing because commented-out blocks rot silently, and
the dead-code rules in `docs/guardrails.md` cannot inspect inside them. Keeping
`#` line comments as the only plain comment format forces disabled code to stay
visible line by line.

## Modules

Here is the smallest module system that respects the Git-first rule:

```monty
use "lib/receipts.monty" { Receipt, read_receipt }

let receipt = read_receipt(image("r.jpg"))
```

1. Imports use a quoted file path relative to the importing file and always end
   in `.monty`. There are no search paths, no registry, and no package manager
   yet. Every dependency stays visible inside the file, and Git handles the
   rest.
2. Every imported name must be listed explicitly, with no globs and no renames.
   Both human readers and models can see every external name that a file uses
   right at the top.
3. A module exports its top-level `let`, `fn`, and `type` declarations. Names
   that begin with a leading underscore remain private.
4. Import cycles are errors. The module graph is a directed acyclic graph, just
   like the cell graph.
5. `monty run`, `fmt`, `lint`, the notebook, and the LSP all follow `use`. A
   module is a library file, meaning that its definitions cannot act as
   notebook cells.

The content-addressed identity model in `docs/proposals/identity.md` extends
directly to modules. A cell that references an imported name depends on that
definition inside the module, hashed in the same way. Editing a library
therefore invalidates only the cells that actually depend on the changed
definition across every notebook that imports it.

Deno shows that direct path and URL imports cover a great deal of ground before
a registry is necessary, and ES modules show how clearly explicit named imports
read. Versioning, remote URLs, and lockfiles can wait until people begin
sharing Monty libraries.

## Rules

1. A doc block SHOULD be attached to a declaration rather than floating on its
   own.
2. Doc references SHOULD resolve, and lint SHOULD fail when any reference is
   unknown.
3. Examples SHOULD run under `monty test` with deterministic seeding.
4. The summary SHOULD fit on one line. Keeping unchecked prose short reduces
   the room for it to drift out of date.
5. Monty SHOULD NOT add block comments.
6. Imports SHOULD name every binding explicitly and SHOULD NOT allow globs.

Measured against the DESIGN.md decision checklist, checked doc references and
doctests require support from the checker and cannot be replaced by a library
or convention. Modules likewise change name resolution, which belongs inside
the checker.

## Proposed implementation

- `monty/lexer.py`: Emit `DOC` tokens carrying the text of `##` lines instead
  of skipping them at line 39. Leave `#` handling unchanged.
- `monty/parser.py`: Collect consecutive `DOC` tokens in the statement parser
  and attach the block to the following `Let`, `FnDef`, or `TypeDecl`, or raise
  an error if none follows. Make `use` a keyword parsed only at the top of a
  file.
- `monty/ast.py`: Add `doc: str | None` to the three declaration nodes, and add
  a `Use(path, names)` node.
- `monty/check.py`: Scan doc blocks for `[name]` references and resolve them
  against scope, `BUILTINS`, and `MEDIA_METHODS`. For `Use`, load, parse, and
  check each module once per program (with cycle detection) and bind the listed
  names.
- `monty/format.py`: Print doc blocks verbatim above their declarations,
  wrapped at the line width. Sort `use` lines to the top of the file.
- `monty/lsp.py`: Show doc blocks on hover and completion, and follow `use`
  imports for go-to-definition.
- `monty/cli.py`: Add `monty doc` and `monty test`. `monty test` also executes
  `assert` statements in `tests/` files, collecting doctests as part of the
  same runner.
- `monty/cells.py`: Count imported names as references in the cell dependency
  graph.
- Tests: Cover doc attachment, the floating-block error, reference resolution,
  unknown-reference hints, passing and failing doctests, `use` binding,
  underscore privacy, cycle errors, and formatter round-trips.

## Implementation notes

The doc-comment half landed with four adjustments:

1. A `##` sequence produces a doc token only at the start of a line. A trailing
   `## remark` after code remains an ordinary comment.
2. Doc blocks may also attach to `native fn` and `native type`, allowing
   packages to document their signatures in the same style.
3. A floating doc block is a parse error rather than a lint warning, because
   `##` is now part of the syntax.
4. `monty doc` prints plain text: one signature per public name with its doc
   block indented beneath it. HTML output can be added later.

The modules proposal above predates the package system and was replaced.
Imports now use `use "spec" as alias` with namespace records and a search path;
`docs/packages.md` is the authoritative design. The rule favouring explicit
naming survives in spirit, because every reference to a module member is
written `alias.name` at the call site.

## Sources

- [Effective Dart, documentation](https://dart.dev/effective-dart/documentation).
  Covers `///` doc comments, square-bracket references, and the one-line
  summary rule.
- [Go doc comments](https://go.dev/doc/comment). Attaches documentation to
  declarations and renders it directly from source.
- Python, [doctest](https://docs.python.org/3/library/doctest.html).
  Introduced runnable examples inside documentation comments.
- Rust,
  [documentation tests](https://doc.rust-lang.org/rustdoc/write-documentation/documentation-tests.html)
  and
  [linking to items by name](https://doc.rust-lang.org/rustdoc/write-documentation/linking-to-items-by-name.html).
  Combines doctests with checked intra-doc links.
- Elixir, [ExUnit.DocTest](https://hexdocs.pm/ex_unit/ExUnit.DocTest.html).
  Runs doctests as ordinary unit tests.
- Knuth, [Literate Programming](https://www-cs-faculty.stanford.edu/~knuth/lp.html)
  (1984). Argues that programs are written for human readers; this design
  adopts a deliberately scaled-down version of that idea.
- MDN,
  [import](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Statements/import).
  Models explicit named imports.
- [Deno, modules](https://docs.deno.com/runtime/fundamentals/modules/).
  Demonstrates path and URL imports without requiring a registry.
