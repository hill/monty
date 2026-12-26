# Doc comments and modules

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. The doc-comment half is implemented, with the notes at the
> end. The modules half is superseded by `packages.md`.

> A doc comment makes three checkable claims, a summary, references and
> examples. Everything else it could say belongs in a contract or a commit
> message.

Monty has `#` line comments, which the lexer discards (`monty/lexer.py:120-130`),
and nothing else. There are no block comments, no doc comments and no
imports. One file is one program. This note adds a doc comment that the
checker reads and a minimal module form, and keeps block comments out on
purpose.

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

`##` starts a doc line. A run of `##` lines forms one doc block and must be
followed by a `let`, `fn` or `type` declaration. A floating doc block is a
lint error, which is what keeps docs anchored to the thing they describe.
Dart writes this as `///` over `//`. In a `#` language the same shape is
`##` over `#`.

The content is Markdown. The first line is the summary and should fit in a
hover. The LSP shows the block on hover and the summary as completion
detail, beside the type it already shows. `monty doc` renders the public
names of a file into HTML with nothing but the source as input.

Ordinary `#` comments stay what they are, free text the tools never read.

## References are checked

`[name]` inside a doc block is a reference, Dart's convention. The checker
resolves it against the names in scope, builtins, methods and declared
types. An unresolved reference is a lint error.

```text
error (line 4): doc reference [mena] is unknown
  try: [mean]
```

This is the enforcement mechanism for stale docs. A doc that names a thing
which was renamed or deleted cannot pass `monty lint`. Renaming a function
therefore fails every doc that mentions it, which is exactly the reminder a
comment cannot give by itself.

## Examples are tests

An indented line inside a doc block that carries `#=>` is a doctest.
`monty test` runs the expression and compares the canonical presentation of
its value against the expected text, the same presentation the REPL prints.
Distribution output is seeded by the doctest's content hash, the rule cells
already follow, so the expected text is stable.

```monty
##   mean(2 to 4)  #=> 2.94
```

Python, Rust and Elixir all learned the same lesson. An example that runs
cannot rot, and an example that rots fails loudly instead of teaching the
next reader something false. Doctests that call models run against the
cache like every other test, and a doctest on an effectful function counts
as effectful for the notebook.

## No block comments

A block comment has two uses, long prose and disabling code. Long prose
belongs in a doc block or a Markdown cell. Disabled code is the thing to
refuse, because it rots invisibly and the dead-code rules in
`docs/guardrails.md` cannot see inside it. Keeping `#` line comments as the
only plain comment means disabled code stays line by line and visible.

## Modules

The smallest module system that respects the Git-first rule.

```monty
use "lib/receipts.monty" { Receipt, read_receipt }

let receipt = read_receipt(image("r.jpg"))
```

1. A path, relative to the importing file, quoted, always ending in
   `.monty`. No search paths, no registry, no package manager yet. What a
   file depends on is visible in the file, and Git carries the rest.
2. Every imported name is listed. No globs and no renames. A reader, and a
   model, sees every foreign name a file may use at the top of the file.
3. A module exports its top-level `let`, `fn` and `type` names. A leading
   underscore keeps a name private.
4. Cycles are errors. The module graph is a DAG like the cell graph.
5. `monty run`, `fmt`, `lint`, the notebook and the LSP all follow `use`.
   A module's cells cannot be notebook cells, a module is a library file.

The content-addressed identity of `docs/proposals/identity.md` extends unchanged, a
cell that uses an imported name depends on the module's definition, hashed
the same way, so editing a library invalidates exactly the dependent cells
in every notebook that imports it.

Deno shows that paths and URLs go a long way before a registry is needed,
and ES modules show that explicit named imports read well. Versioning,
URLs and a lockfile can wait until someone shares a monty library.

## Rules

1. A doc block SHOULD sit on a declaration, never float.
2. References SHOULD resolve, and lint SHOULD fail when they do not.
3. Examples SHOULD run under `monty test` with seeded presentation.
4. The summary SHOULD be one line. Prose that cannot be checked stays
   short, so it has little room to lie.
5. Monty SHOULD NOT add block comments.
6. Imports SHOULD name every binding and SHOULD NOT glob.

Against the DESIGN.md decision checklist, doc references and doctests need
the checker, so they cannot be a convention or a library, and modules
change name resolution, which is the checker's ground.

## Proposed implementation

- `monty/lexer.py`. `##` lines become `DOC` tokens carrying their text
  instead of being skipped at line 39. `#` handling is untouched.
- `monty/parser.py`. A statement parser collects a run of `DOC` tokens and
  attaches the block to the following `Let`, `FnDef` or `TypeDecl`, or
  errors. `use` becomes a keyword parsed only at the top of a file.
- `monty/ast.py`. `doc: str | None` on the three declaration nodes, and a
  `Use(path, names)` node.
- `monty/check.py`. Doc references parsed with a small `[name]` scanner and
  resolved against scope, `BUILTINS` and `MEDIA_METHODS`. `Use` loads,
  parses and checks the module once per program, with a cycle check, and
  binds the listed names.
- `monty/format.py`. Doc blocks print verbatim above their declaration,
  wrapped at the line width. `use` lines sort first.
- `monty/lsp.py`. Hover and completion read the doc. Go-to-definition
  crosses `use`.
- `monty/cli.py`. `monty doc` and `monty test`. `monty test` also runs
  `assert` statements in `tests/` files, doctests are one collector inside
  it.
- `monty/cells.py`. Imported names count as references for the cell graph.
- Tests. Doc attachment and the floating-block error, reference resolution
  and the unknown-reference hint, a passing and a failing doctest, `use`
  binding, privacy underscore, cycle error, and formatter round trips.

## Implementation notes

The doc-comment half landed with four decisions.

1. A `##` line is a doc token only at the start of a line. A trailing
   `## remark` after code stays an ordinary comment.
2. Docs may also sit on `native fn` and `native type`, since packages
   document their signatures the same way.
3. A floating doc block is a parse error, not a lint warning, because
   `##` is syntax now.
4. `monty doc` prints plain text, one signature per public name with its
   doc block indented below. HTML can come later.

The modules section above predates the package system and lost. Imports
are `use "spec" as alias` with namespace records and a search path, and
`docs/packages.md` is the design of record. The rules about explicit
naming survive in spirit, every use of a module name is written
`alias.name` at the call site.

## Sources

- [Effective Dart, documentation](https://dart.dev/effective-dart/documentation).
  `///` doc comments, square-bracket references, the one-line summary rule.
- [Go doc comments](https://go.dev/doc/comment). Docs attached to
  declarations and rendered from source alone.
- Python, [doctest](https://docs.python.org/3/library/doctest.html). The
  original examples-as-tests.
- Rust,
  [documentation tests](https://doc.rust-lang.org/rustdoc/write-documentation/documentation-tests.html)
  and
  [linking to items by name](https://doc.rust-lang.org/rustdoc/write-documentation/linking-to-items-by-name.html).
  Doctests in doc comments and checked intra-doc links.
- Elixir, [ExUnit.DocTest](https://hexdocs.pm/ex_unit/ExUnit.DocTest.html).
  Doctests promoted to ordinary unit tests.
- Knuth, [Literate Programming](https://www-cs-faculty.stanford.edu/~knuth/lp.html)
  (1984). The argument that programs are written for people, and the
  ancestor this note deliberately scales down.
- MDN,
  [import](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Statements/import).
  Explicit named imports.
- [Deno, modules](https://docs.deno.com/runtime/fundamentals/modules/).
  Path and URL imports with no registry.
