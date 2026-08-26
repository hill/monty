"""Git-friendly notebook cells embedded in ordinary Monty source files."""

import hashlib
import re
from dataclasses import dataclass, fields, is_dataclass

from . import ast as A
from .check import BUILTINS
from .parser import parse

CELL_MARKER = re.compile(
    r"^#\s*%%"
    r"(?:\s+\[(?P<kind>markdown)\])?"
    r"(?:\s+(?P<name>[A-Za-z0-9][A-Za-z0-9_.-]*))?"
    r"\s*$"
)
EFFECTFUL_CALLS = {"print", "image", "audio", "video", "read", "json", "stdin", "tail", "watch", "connect", "serve"}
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

    def replace_cell(self, index: int, display_source: str) -> str:
        return self.replace_cells({index: display_source})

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
    from .types import type_refs

    if ann is None:
        return
    for name in type_refs(ann):
        if name not in bound:
            references.add(name)


def _walk_expression(node, bound: set[str], references: set[str]) -> bool:
    if isinstance(node, A.Name):
        if node.ident not in bound and node.ident not in BUILTINS:
            references.add(node.ident)
        return False
    if isinstance(node, (A.As, A.Sift)):
        _annotation_refs(node.type, bound, references)
    if isinstance(node, A.FnExpr):
        effectful = False
        for param in node.params:
            _annotation_refs(param.ann, bound, references)
            if param.default is not None:
                effectful |= _walk_expression(param.default, bound, references)
        _annotation_refs(node.ret_ann, bound, references)
        inner = set(bound) | {param.name for param in node.params if param.name}
        for param in node.params:
            if param.pattern is not None:
                inner.update(A.pattern_names(param.pattern))
        return effectful | _walk_statements(node.body, inner, references, set())
    if isinstance(node, A.Match):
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
    effectful = False
    if isinstance(node, A.Call) and isinstance(node.fn, A.Name):
        effectful = node.fn.ident in EFFECTFUL_CALLS
    if isinstance(node, A.Method):
        effectful = node.name in EFFECTFUL_METHODS
    if not is_dataclass(node):
        return effectful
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


def _walk_statements(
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
            case A.Assign(target=target, value=value):
                if isinstance(target, A.Name) and target.ident not in bound:
                    mutations.add(target.ident)
                effectful |= _walk_expression(target, bound, references)
                effectful |= _walk_expression(value, bound, references)
                effectful = True
            case A.FnDef(name=name, params=params, body=body, ret_ann=ret_ann, tyvars=tyvars):
                bound.add(name)
                ann_bound = bound | set(tyvars)
                for param in params:
                    _annotation_refs(param.ann, ann_bound, references)
                    if param.default is not None:
                        effectful |= _walk_expression(param.default, bound, references)
                _annotation_refs(ret_ann, ann_bound, references)
                function_bound = set(bound) | {param.name for param in params if param.name}
                for param in params:
                    if param.pattern is not None:
                        function_bound.update(A.pattern_names(param.pattern))
                effectful |= _walk_statements(
                    body, function_bound, references, mutations
                )
            case A.If(cond=condition, then=then, other=other):
                effectful |= _walk_expression(condition, bound, references)
                effectful |= _walk_statements(
                    then, set(bound), references, mutations
                )
                if other:
                    effectful |= _walk_statements(
                        other, set(bound), references, mutations
                    )
            case A.For(var=variable, iterable=iterable, body=body, pattern=pattern):
                effectful |= _walk_expression(iterable, bound, references)
                loop_bound = set(bound) | {variable}
                if pattern is not None:
                    loop_bound.update(A.pattern_names(pattern))
                effectful |= _walk_statements(body, loop_bound, references, mutations)
            case A.Return(value=value):
                if value is not None:
                    effectful |= _walk_expression(value, bound, references)
            case A.While(cond=condition, body=body):
                effectful |= _walk_expression(condition, bound, references)
                effectful |= _walk_statements(body, set(bound), references, mutations)
            case A.Yield(value=value):
                effectful |= _walk_expression(value, bound, references)
            case A.TestDef(body=body, var=variable, cases=cases, pattern=pattern):
                # A test defines nothing and does not run under `monty run`,
                # so it is never effectful; its references still matter.
                test_bound = set(bound)
                if cases is not None:
                    _walk_expression(cases, bound, references)
                    test_bound.add(variable)
                    if pattern is not None:
                        test_bound.update(A.pattern_names(pattern))
                _walk_statements(body, test_bound, references, set())
            case A.Use(alias=alias):
                bound.add(alias)
            case A.Foreign(decls=decls):
                for decl in decls:
                    bound.add(decl.name)
            case A.NativeType(name=name):
                bound.add(name)
            case A.NativeFn(name=name, params=params, ret_ann=ret_ann, tyvars=tyvars):
                bound.add(name)
                ann_bound = bound | set(tyvars)
                for param in params:
                    _annotation_refs(param.ann, ann_bound, references)
                _annotation_refs(ret_ann, ann_bound, references)
            case A.Hook(body=body):
                _walk_statements(body, set(bound), references, set())
            case A.Assert(expr=expr, body=body):
                if expr is not None:
                    effectful |= _walk_expression(expr, bound, references)
                else:
                    effectful |= _walk_statements(body, set(bound), references, mutations)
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
