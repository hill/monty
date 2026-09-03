"""Structured documentation for a monty file or a package.

Two halves, joined by name. Parsing gives the doc comments, the doctests and
the signatures as written; checking gives the export set and the types the
author did not write down. Neither half is enough on its own, so `package`
runs both.

`monty doc` and anything that reads `monty doc --json` share `signature`, so
the line printed in a terminal is the line rendered on a page.
"""

from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import NamedTuple

from . import ast as A
from . import modules
from .format import Formatter
from .parser import parse
from .types import pretty_type, tyvar_source

# The one node set for "a file's top-level definitions". Everything that
# lists what a file declares reads this and narrows it by kind.
DEFINITION_NODES = (A.FnDef, A.NativeFn, A.TypeDecl, A.NativeType, A.Let, A.TestDef)


@dataclass
class Doctest:
    """One `#=>` example lifted out of a doc comment."""

    expression: str
    expected: str
    line: int


@dataclass
class Entry:
    name: str
    kind: str  # "fn" | "type" | "native fn" | "native type" | "let"
    signature: str
    doc: str | None
    doctests: list = field(default_factory=list)
    file: str = ""
    line: int = 0


@dataclass
class Package:
    name: str
    path: str
    summary: str
    description: str = ""
    example: str = ""
    files: list = field(default_factory=list)
    entries: list = field(default_factory=list)
    uses: list = field(default_factory=list)
    native: bool = False


def signature(stmt, formatter: Formatter, inferred: dict | None = None) -> str | None:
    """The one rendering of a declaration's signature. `inferred` supplies a
    type for a `let` the author left unannotated, which only the checker
    knows."""
    name = getattr(stmt, "name", None)
    if name is None:
        return None
    if isinstance(stmt, (A.FnDef, A.NativeFn)):
        params = ", ".join(formatter.param_source(p) for p in stmt.params)
        generics = tyvar_source(stmt.tyvars, stmt.bounds)
        ret = f" -> {pretty_type(stmt.ret_ann)}" if stmt.ret_ann is not None else ""
        return f"fn {name}{generics}({params}){ret}"
    if isinstance(stmt, A.NativeType):
        return f"native type {name}"
    if isinstance(stmt, A.TypeDecl):
        return f"type {name} = {pretty_type(stmt.type)}"
    if isinstance(stmt, A.Let):
        written = (inferred or {}).get(name)
        return f"let {name}: {written}" if written else f"let {name}"
    return None


def kind_of(stmt) -> str:
    if isinstance(stmt, A.FnDef):
        return "fn"
    if isinstance(stmt, A.NativeFn):
        return "native fn"
    if isinstance(stmt, A.NativeType):
        return "native type"
    if isinstance(stmt, A.TypeDecl):
        return "type"
    if isinstance(stmt, A.TestDef):
        return "test"
    return "let"


class Definition(NamedTuple):
    node: object
    name: str
    kind: str
    line: int
    end_line: int


def definitions(stmts) -> list[Definition]:
    """Every top-level definition in one program, in source order.

    Callers narrow by kind: the Mentat has no use for a test, an outline
    wants them all, and `monty doc` drops the private names."""
    return [
        Definition(stmt, stmt.name, kind_of(stmt), stmt.line, A.last_line(stmt))
        for stmt in stmts
        if isinstance(stmt, DEFINITION_NODES) and getattr(stmt, "name", None)
    ]


def doctests_of(stmt) -> list:
    """Every `#=>` example on one declaration, in source order."""
    doc = getattr(stmt, "doc", None)
    if doc is None:
        return []
    found = []
    for offset, line in enumerate(doc.split("\n")):
        if "#=>" not in line:
            continue
        expression, _, expected = line.partition("#=>")
        if expression.strip():
            found.append(
                Doctest(expression.strip(), expected.strip(), stmt.doc_line + offset)
            )
    return found


def entries(source: str, *, file: str = "", inferred: dict | None = None) -> list:
    """Every public declaration in one file. Names beginning with `_` are
    private and never appear."""
    formatter = Formatter("")
    return [
        Entry(
            name=definition.name,
            kind=definition.kind,
            signature=signature(definition.node, formatter, inferred),
            doc=getattr(definition.node, "doc", None),
            doctests=doctests_of(definition.node),
            file=file,
            line=definition.line,
        )
        for definition in definitions(parse(source))
        if definition.kind != "test" and not definition.name.startswith("_")
    ]


def banner(source: str) -> tuple:
    """A module's own description, from the run of `#` comments it opens with.

    The convention std, sys and web already follow: a one-line summary, then
    paragraphs separated by a bare `#`, then an indented example. It cannot be
    a `##` block, because a doc comment attached to nothing is a parse error.

    Returns (summary, description, example)."""
    body = []
    for line in source.splitlines():
        stripped = line.strip()
        if not stripped:
            break
        if not stripped.startswith("#") or stripped.startswith("##"):
            break
        body.append(stripped[1:])

    paragraphs, example, current = [], [], []
    for line in body:
        if line.startswith("    ") and line.strip():
            example.append(line)
            continue
        if not line.strip():
            if current:
                paragraphs.append(" ".join(current))
                current = []
            continue
        current.append(line.strip())
    if current:
        paragraphs.append(" ".join(current))

    # Dedent the example by its own common indent rather than a fixed amount,
    # because the comment marker has already been stripped off the front.
    if example:
        pad = min(len(x) - len(x.lstrip()) for x in example)
        example = [x[pad:] for x in example]

    summary = paragraphs[0] if paragraphs else ""
    description = " ".join(paragraphs[1:])
    return summary, description, "\n".join(example)


def package(spec: str, importer: Path | None = None, *, check: bool = True) -> Package:
    """Documentation for a whole package, resolved the way `use` resolves it.

    `Loader.check` runs no user code, so this is safe on a package that opens
    sockets or loads a shared library at its top level."""
    importer = importer or (Path.cwd() / "-")
    target = modules.resolve(spec, importer)
    sources = modules.sources(target) if target.is_dir() else [target]

    inferred: dict = {}
    if check:
        module = modules.Loader().check(spec, importer)
        inferred = {
            name: pretty_type(binding.type) for name, binding in module.values.items()
        }

    found, uses = [], []
    for source_path in sources:
        text = source_path.read_text()
        found.extend(entries(text, file=source_path.name, inferred=inferred))
        for stmt in parse(text):
            use = isinstance(stmt, A.Use) and not stmt.path.startswith(("./", "../"))
            if use and stmt.path not in uses:
                uses.append(stmt.path)

    summary, description, example = banner(sources[0].read_text()) if sources else ("", "", "")
    return Package(
        name=modules.default_alias(spec),
        path=str(target),
        summary=summary,
        description=description,
        example=example,
        files=[p.name for p in sources],
        entries=found,
        uses=uses,
        native=modules.native_path(target) is not None,
    )


def to_json(pkg: Package) -> dict:
    return asdict(pkg)
