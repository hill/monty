"""Git-friendly notebook cells embedded in ordinary Monty source files."""

import hashlib
import re
from dataclasses import dataclass, fields, is_dataclass

from . import ast as A
from .check import BUILTINS
from .parser import parse
from .types import type_refs

CELL_MARKER = re.compile(
    r"^#\s*%%"
    r"(?:\s+\[(?P<kind>markdown)\])?"
    r"(?:\s+(?P<name>[A-Za-z0-9][A-Za-z0-9_.-]*))?"
    r"\s*$"
)
EFFECTFUL_CALLS = {"print", "image", "audio", "video", "read", "json", "files", "stdin", "tail", "watch", "connect", "serve"}
EFFECTFUL_METHODS = {
    "ask", "count", "describe", "find", "frames", "text", "sh", "write", "env", "cwd",
    # sys entropy and the web package. Module calls parse as methods, so
    # these names keep notebook cells from running network code unasked.
    "random",
    "get", "post", "request", "json", "markdown", "events",
    "ws", "ws_send", "ws_messages", "listen", "reply",
}


@dataclass(frozen=True)
class Cell:
    index: int
    kind: str
    name: str | None
    source: str
    marker: str | None
    start_line: int
    content_start: int
    content_end: int

    @property
    def display_source(self) -> str:
        if self.kind != "markdown":
            return self.source
        rendered = []
        for line in self.source.splitlines():
            if line.startswith("# "):
                rendered.append(line[2:])
            elif line == "#":
                rendered.append("")
            elif line.startswith("#"):
                rendered.append(line[1:])
            else:
                rendered.append(line)
        return "\n".join(rendered).rstrip("\n")

    def stored_source(self, display_source: str, newline: str = "\n") -> str:
        text = newline.join(display_source.rstrip("\r\n").splitlines())
        if self.kind == "code":
            return text + newline if text else ""
        stored = newline.join(f"# {line}" if line else "#" for line in text.splitlines())
        return stored + newline if stored else ""


@dataclass(frozen=True)
class CellAnalysis:
    definitions: frozenset[str]
    references: frozenset[str]
    effectful: bool
    mutations: frozenset[str] = frozenset()


@dataclass
class NotebookDocument:
    source: str
    cells: list[Cell]

    @property
    def revision(self) -> str:
        return hashlib.sha256(self.source.encode()).hexdigest()

    def replace_cells(self, replacements: dict[int, str]) -> str:
        newline = "\r\n" if "\r\n" in self.source else "\n"
        updated = self.source
        for index in sorted(replacements, reverse=True):
            cell = self.cells[index]
            replacement = cell.stored_source(replacements[index], newline)
            updated = (
                updated[: cell.content_start]
                + replacement
                + updated[cell.content_end :]
            )
        return updated

    def analyses(self) -> list[CellAnalysis]:
        return [analyze_cell(cell) for cell in self.cells]

    # A structural edit rebuilds the file from its cells, since a marker
    # line is the only thing between one cell's text and the next. Text
    # inside a cell is kept byte for byte.

    def _newline(self) -> str:
        return "\r\n" if "\r\n" in self.source else "\n"

    def _rebuild(self, cells: list) -> str:
        newline = self._newline()
        pieces = []
        for kind, name, source, marked in cells:
            if marked:
                pieces.append(marker_line(kind, name) + newline)
            pieces.append(source)
        return "".join(pieces)

    def _parts(self) -> list:
        return [(cell.kind, cell.name, cell.source, cell.marker is not None) for cell in self.cells]

    def rename_cell(self, index: int, name: str | None) -> str:
        cell = self.cells[index]
        if cell.marker is None:
            raise ValueError("the text before the first cell marker has no name to change")
        parts = self._parts()
        parts[index] = (cell.kind, name, cell.source, True)
        return self._rebuild(parts)

    def insert_cell(self, after: int, kind: str, source: str = "") -> str:
        """A new cell after the one at `after`, or at the top for -1. Text
        before the first marker has no marker of its own, so a cell cannot
        go above it."""
        if after == -1 and self.cells and self.cells[0].marker is None:
            raise ValueError("a cell cannot go above the text before the first marker")
        newline = self._newline()
        parts = self._parts()
        if parts and after >= 0 and not parts[after][2].endswith(("\n", "\r\n")):
            kind0, name0, source0, marked0 = parts[after]
            parts[after] = (kind0, name0, source0 + newline, marked0)
        parts.insert(after + 1, (kind, None, source, True))
        return self._rebuild(parts)

    def convert_cell(self, index: int, kind: str) -> str:
        """The same text as a cell of the other kind. Code becomes a comment
        block and a comment block becomes code, so nothing is lost either
        way."""
        cell = self.cells[index]
        if cell.marker is None:
            raise ValueError("the text before the first cell marker keeps its kind")
        if kind not in ("code", "markdown") or kind == cell.kind:
            return self.source
        newline = self._newline()
        body = cell.display_source.rstrip("\r\n")
        # The blank lines after a cell are its spacing, not its text, so
        # they cross over untouched.
        tail = cell.source[len(cell.source.rstrip("\r\n")) :] or newline
        if kind == "markdown":
            source = newline.join(f"# {line}" if line else "#" for line in body.splitlines())
        else:
            source = body
        source = source + tail if source else tail
        parts = self._parts()
        parts[index] = (kind, cell.name, source, True)
        return self._rebuild(parts)

    def delete_cell(self, index: int) -> str:
        parts = self._parts()
        del parts[index]
        return self._rebuild(parts)

    def dependencies(
        self, analyses: list[CellAnalysis] | None = None
    ) -> dict[int, set[int]]:
        analyses = self.analyses() if analyses is None else analyses
        owners: dict[str, int] = {}
        dependencies = {cell.index: set() for cell in self.cells}
        for cell, analysis in zip(self.cells, analyses):
            if cell.kind == "markdown":
                continue
            for reference in analysis.references:
                if reference in owners:
                    dependencies[cell.index].add(owners[reference])
            for definition in analysis.definitions:
                owners[definition] = cell.index
        return dependencies


def _line_offsets(lines: list[str]) -> list[int]:
    offsets = [0]
    for line in lines:
        offsets.append(offsets[-1] + len(line))
    return offsets


def _markers(lines: list[str]) -> list[tuple[int, re.Match]]:
    found = []
    in_string = False
    escaped = False
    for index, line in enumerate(lines):
        candidate = CELL_MARKER.match(line.rstrip("\r\n")) if not in_string else None
        if candidate:
            found.append((index, candidate))
        for char in line:
            if in_string:
                if escaped:
                    escaped = False
                elif char == "\\":
                    escaped = True
                elif char == '"':
                    in_string = False
            elif char == "#":
                break
            elif char == '"':
                in_string = True
    return found


def marker_line(kind: str, name: str | None) -> str:
    if name is not None and not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*", name):
        raise ValueError("a cell name is letters, digits, dots, dashes and underscores")
    marker = "# %% [markdown]" if kind == "markdown" else "# %%"
    return f"{marker} {name}" if name else marker


def parse_notebook(source: str) -> NotebookDocument:
    lines = source.splitlines(keepends=True)
    offsets = _line_offsets(lines)
    markers = _markers(lines)
    if not markers:
        return NotebookDocument(
            source,
            [Cell(0, "code", None, source, None, 1, 0, len(source))],
        )

    cells = []
    first_marker_line = markers[0][0]
    preamble = "".join(lines[:first_marker_line])
    if preamble.strip():
        cells.append(
            Cell(
                len(cells),
                "code",
                None,
                preamble,
                None,
                1,
                0,
                offsets[first_marker_line],
            )
        )

    for marker_index, (line_index, match) in enumerate(markers):
        next_line = markers[marker_index + 1][0] if marker_index + 1 < len(markers) else len(lines)
        content_line = line_index + 1
        kind = "markdown" if match.group("kind") else "code"
        cells.append(
            Cell(
                len(cells),
                kind,
                match.group("name"),
                "".join(lines[content_line:next_line]),
                lines[line_index].rstrip("\r\n"),
                content_line + 1,
                offsets[content_line],
                offsets[next_line],
            )
        )
    return NotebookDocument(source, cells)


def _annotation_refs(ann, bound: set[str], references: set[str]) -> None:
    if ann is None:
        return
    for name in type_refs(ann):
        if name not in bound:
            references.add(name)


def _param_scope(params: list, bound: set[str]) -> set[str]:
    """The scope a body runs in, with every parameter bound."""
    inner = set(bound) | {param.name for param in params if param.name}
    for param in params:
        if param.pattern is not None:
            inner.update(A.pattern_names(param.pattern))
    return inner


def _signature_refs(params, ret_ann, bound, ann_bound, references) -> bool:
    """Annotations and defaults. A default is evaluated where the function
    is defined, so it reads the scope around it rather than the body's."""
    effectful = False
    for param in params:
        _annotation_refs(param.ann, ann_bound, references)
        if param.default is not None:
            effectful |= _walk_expression(param.default, bound, references)
    _annotation_refs(ret_ann, ann_bound, references)
    return effectful


def _fn_expr_refs(node, bound: set[str], references: set[str]) -> bool:
    effectful = _signature_refs(node.params, node.ret_ann, bound, bound, references)
    inner = _param_scope(node.params, bound)
    return effectful | _walk_statements(node.body, inner, references, set())


def _match_refs(node, bound: set[str], references: set[str]) -> bool:
    effectful = _walk_expression(node.subject, bound, references)
    for arm in node.arms:
        inner = set(bound) | set(A.pattern_names(arm.pattern))
        if arm.guard is not None:
            effectful |= _walk_expression(arm.guard, inner, references)
        if isinstance(arm.body, list):
            effectful |= _walk_statements(arm.body, inner, references, set())
        else:
            effectful |= _walk_expression(arm.body, inner, references)
    return effectful


def _acts(node) -> bool:
    """Whether the node itself reaches outside the program."""
    if isinstance(node, A.Call) and isinstance(node.fn, A.Name):
        return node.fn.ident in EFFECTFUL_CALLS
    if isinstance(node, A.Method):
        return node.name in EFFECTFUL_METHODS
    return False


def _child_refs(node, bound: set[str], references: set[str]) -> bool:
    """Every child of a node that opens no scope of its own. A field may
    hold a node, a list of them, or tuples pairing a name with one."""
    effectful = False
    for field in fields(node):
        if field.name in {"line", "col", "ann", "ret_ann"}:
            continue
        value = getattr(node, field.name)
        values = value if isinstance(value, list) else [value]
        for item in values:
            if isinstance(item, tuple):
                for part in item:
                    effectful |= _walk_expression(part, bound, references)
            elif isinstance(item, A.Node):
                effectful |= _walk_expression(item, bound, references)
    return effectful


def _walk_expression(node, bound: set[str], references: set[str]) -> bool:
    if isinstance(node, A.Name):
        if node.ident not in bound and node.ident not in BUILTINS:
            references.add(node.ident)
        return False
    if isinstance(node, A.As):
        _annotation_refs(node.type, bound, references)
    if isinstance(node, A.FnExpr):
        return _fn_expr_refs(node, bound, references)
    if isinstance(node, A.Match):
        return _match_refs(node, bound, references)
    if not is_dataclass(node):
        return False
    return _acts(node) | _child_refs(node, bound, references)


def _assign_refs(s, bound: set[str], references: set[str], mutations: set[str]) -> None:
    """A name assigned without being declared here belongs to another
    cell, and a notebook has no order in which that would be sound."""
    if isinstance(s.target, A.Name) and s.target.ident not in bound:
        mutations.add(s.target.ident)
    _walk_expression(s.target, bound, references)
    _walk_expression(s.value, bound, references)


def _fn_def_refs(s, bound: set[str], references: set[str], mutations: set[str]) -> bool:
    # The name is bound before the body is walked, so a recursive call
    # does not read as a reference to another cell.
    bound.add(s.name)
    effectful = _signature_refs(
        s.params, s.ret_ann, bound, bound | set(s.tyvars), references
    )
    inner = _param_scope(s.params, bound)
    return effectful | _walk_statements(s.body, inner, references, mutations)


def _for_refs(s, bound: set[str], references: set[str], mutations: set[str]) -> bool:
    effectful = _walk_expression(s.iterable, bound, references)
    loop_bound = set(bound) | set(A.pattern_names(s.target))
    return effectful | _walk_statements(s.body, loop_bound, references, mutations)


def _test_refs(s, bound: set[str], references: set[str]) -> None:
    """A test defines nothing and does not run under `monty run`, so it is
    never effectful. Its references still matter."""
    test_bound = set(bound)
    if s.cases is not None:
        _walk_expression(s.cases, bound, references)
        test_bound.update(A.pattern_names(s.target))
    _walk_statements(s.body, test_bound, references, set())


def _native_fn_refs(s, bound: set[str], references: set[str]) -> None:
    bound.add(s.name)
    ann_bound = bound | set(s.tyvars)
    for param in s.params:
        _annotation_refs(param.ann, ann_bound, references)
    _annotation_refs(s.ret_ann, ann_bound, references)


def _walk_statements(  # noqa: C901 - one arm per statement kind, so the count is the grammar's
    statements: list,
    bound: set[str],
    references: set[str],
    mutations: set[str],
) -> bool:
    effectful = False
    for statement in statements:
        match statement:
            case A.TypeDecl(name=name, type=t, tyvars=tyvars):
                _annotation_refs(t, bound | set(tyvars), references)
                bound.add(name)
            case A.Let(name=name, value=value, ann=ann):
                _annotation_refs(ann, bound, references)
                effectful |= _walk_expression(value, bound, references)
                bound.add(name)
            case A.LetPattern(pattern=pattern, value=value):
                effectful |= _walk_expression(value, bound, references)
                bound.update(A.pattern_names(pattern))
            case A.LetPair(first=first, second=second, value=value):
                effectful |= _walk_expression(value, bound, references)
                bound.add(first)
                bound.add(second)
            case A.Assign():
                _assign_refs(statement, bound, references, mutations)
                effectful = True
            case A.FnDef():
                effectful |= _fn_def_refs(statement, bound, references, mutations)
            case A.If(cond=condition, then=then, other=other):
                effectful |= _walk_expression(condition, bound, references)
                effectful |= _walk_statements(then, set(bound), references, mutations)
                effectful |= _walk_statements(other or [], set(bound), references, mutations)
            case A.For():
                effectful |= _for_refs(statement, bound, references, mutations)
            case A.Return(value=None):
                pass
            case A.Return(value=value):
                effectful |= _walk_expression(value, bound, references)
            case A.While(cond=condition, body=body):
                effectful |= _walk_expression(condition, bound, references)
                effectful |= _walk_statements(body, set(bound), references, mutations)
            case A.Yield(value=value):
                effectful |= _walk_expression(value, bound, references)
            case A.TestDef():
                _test_refs(statement, bound, references)
            case A.Use(alias=alias):
                bound.add(alias)
            case A.Foreign(decls=decls):
                bound.update(decl.name for decl in decls)
            case A.NativeType(name=name):
                bound.add(name)
            case A.NativeFn():
                _native_fn_refs(statement, bound, references)
            case A.Hook(body=body):
                _walk_statements(body, set(bound), references, set())
            case A.AssertFails(body=body):
                effectful |= _walk_statements(body, set(bound), references, mutations)
            case A.Assert(expr=expr):
                effectful |= _walk_expression(expr, bound, references)
            case A.ExprStmt(expr=expression):
                effectful |= _walk_expression(expression, bound, references)
    return effectful


def analyze_cell(cell: Cell) -> CellAnalysis:
    if cell.kind == "markdown" or not cell.source.strip():
        return CellAnalysis(frozenset(), frozenset(), False)
    statements = parse(cell.source)
    definitions = {
        statement.name
        for statement in statements
        if isinstance(statement, (A.Let, A.FnDef, A.TypeDecl))
    } | {
        name
        for statement in statements
        if isinstance(statement, A.LetPair)
        for name in (statement.first, statement.second)
    } | {
        name
        for statement in statements
        if isinstance(statement, A.LetPattern)
        for name in A.pattern_names(statement.pattern)
    } | {
        statement.alias for statement in statements if isinstance(statement, A.Use)
    } | {
        statement.name
        for statement in statements
        if isinstance(statement, (A.NativeType, A.NativeFn))
    } | {
        decl.name
        for statement in statements
        if isinstance(statement, A.Foreign)
        for decl in statement.decls
    }
    references: set[str] = set()
    mutations: set[str] = set()
    effectful = _walk_statements(statements, set(), references, mutations)
    references -= definitions
    return CellAnalysis(
        frozenset(definitions),
        frozenset(references),
        effectful,
        frozenset(mutations),
    )


def notebook_errors(
    document: NotebookDocument, analyses: list[CellAnalysis] | None = None
) -> list[str]:
    errors = []
    names = {}
    definitions = {}
    analyses = document.analyses() if analyses is None else analyses
    for cell, analysis in zip(document.cells, analyses):
        if cell.name:
            if cell.name in names:
                errors.append(f"duplicate cell name {cell.name!r}")
            names[cell.name] = cell.index
        for name in analysis.mutations:
            if name in definitions:
                errors.append(
                    f"cell {cell.index} mutates {name!r} from cell {definitions[name]}; "
                    "define a new value with let instead"
                )
        for name in analysis.definitions:
            if name in definitions:
                errors.append(
                    f"name {name!r} is defined by both cell {definitions[name]} and cell {cell.index}"
                )
            definitions[name] = cell.index
    return errors
