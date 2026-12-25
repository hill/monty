"""Language server for monty. Diagnostics, hover types, completion and
go-to-definition all come from the real parser and checker.

Notebook cells are checked as one program in cell order, so a name defined in
an earlier cell resolves in a later one, and positions map back to the cell
they came from."""

import re
from dataclasses import dataclass
from pathlib import Path

try:
    from lsprotocol import types as lsp
    from pygls.server import LanguageServer
except ModuleNotFoundError as error:  # the server is an optional install
    raise SystemExit(
        "error: the python packages 'pygls' and 'lsprotocol' are not installed"
        "\n  try: uv sync --extra lsp"
    ) from error

from . import analysis, docs, lexer
from . import types as T
from .errors import MontyError
from .parser import parse
from .signatures import SIGNATURES, by_name, render
from .types import STR, AliasScheme, FnT, ListT, RecordT, StreamT, pretty_type
from .values import pretty

NOTEBOOK_TYPE = "monty-notebook"

# Words worth offering: the reserved set plus the soft keywords, which are
# operators a caller still wants completed and are legal names besides.
SOFT_KEYWORDS = ["where", "before", "after", "to", "near", "within"]
KEYWORDS = sorted(lexer.KEYWORDS) + SOFT_KEYWORDS


def _builtin_docs() -> dict:
    """Every builtin's signature and first doc line, read from the one
    written form of the builtin table."""
    source = (Path(__file__).parent / "builtins.mt").read_text()
    found = {}
    for entry in docs.entries(source):
        summary = (entry.doc or "").split("\n")[0]
        found[entry.name] = f"{entry.signature}, {summary}" if summary else entry.signature
    return found


BUILTINS = _builtin_docs()

def _recv_label(t) -> str:
    """The receiver a type dispatches on, spelled as signatures.py spells
    it. A subtype answers to its base, so a Region reads as an Image."""
    if isinstance(t, ListT):
        return "T[]"
    if isinstance(t, StreamT):
        return "Stream[T]"
    if isinstance(t, T.MapT):
        return "Map[K, V]"
    if isinstance(t, T.SetT):
        return "Set[T]"
    if isinstance(t, T.TableT):
        return "Table[T]"
    if isinstance(t, T.ColumnT):
        return "Column[T]"
    if t == STR:
        return "str"
    name = getattr(t, "name", "")
    if not any(recv == name for recv, _ in SIGNATURES):
        base = T.SUPERTYPE.get(t)
        if base is not None:
            return _recv_label(base)
    return name


def _receiver_label(result, before: str, method: str = "") -> str:
    """The receiver spelling for the `x.` the cursor sits after, or "" when
    the text does not name something whose type is known. Naming a method
    looks for its call instead, for a cursor sitting inside the brackets."""
    tail = rf"\.\s*{re.escape(method)}\s*\($" if method else r"\.\w*$"
    match = re.search(r"([A-Za-z_][A-Za-z0-9_]*)\s*" + tail, before)
    if match is None or result is None:
        return ""
    for occ in result.occs:
        if occ.name == match.group(1) and occ.kind != "type":
            return _recv_label(occ.type)
    return ""


def _method_sigs(name: str, recv: str = "") -> list:
    """The meanings of a method name, narrowed to a receiver when one is
    known. With no receiver every meaning shows, because picking one
    arbitrarily is how a hover comes to describe the wrong method."""
    found = SIGNATURES.get((recv, name)) if recv else None
    return [found] if found is not None else by_name(name)


def _method_doc(name: str, recv: str = "") -> str:
    sigs = _method_sigs(name, recv)
    return "\n\n".join(f"```monty\n{s.render()}\n```\n{s.doc}" for s in sigs)


OPERATOR_DOCS = {
    "~": "similarity: media ~ \"text\" -> num in about [0, 1]",
    "@": "confidence: evidence @ 0.9 -> bool, or regions @ 0.9 -> filtered list",
    "??": "default: (T? ?? T) -> T; the right side runs only when the left is missing",
    "&": "record composition in a type: Receipt & {seen: dur}",
    "|>": "pipe: x |> f(a) calls f(x, a), a suffix at dot precedence, so it chains left to right",
    "to": "estimate: 20 to 40 -> Dist[num], a stated 90% interval, lognormal when both ends are positive",
    "near": "close enough: a near b -> bool, one part in a million by default; lifts over Dist",
    "within": "the tolerance for near: cost near 3.5 within 0.2",
}

server = LanguageServer(
    "monty-lsp",
    "0.1.0",
    notebook_document_sync=lsp.NotebookDocumentSyncOptions(
        notebook_selector=[
            lsp.NotebookDocumentSyncOptionsNotebookSelectorType1(
                notebook=lsp.NotebookDocumentFilter_Type1(notebook_type=NOTEBOOK_TYPE),
                cells=[
                    lsp.NotebookDocumentSyncOptionsNotebookSelectorType1CellsType(
                        language="monty"
                    )
                ],
            )
        ]
    ),
)

# Last good analysis per URI, so hover survives a mid-edit parse error.
_last_good: dict[str, object] = {}
# The assembled program per notebook URI.
_programs: dict[str, "Program"] = {}


@dataclass(frozen=True)
class Span:
    uri: str
    start: int
    lines: int


@dataclass(frozen=True)
class Program:
    """Code cells joined into one source, with each cell's line range."""

    source: str
    spans: tuple[Span, ...]

    @classmethod
    def from_cells(cls, cells: list[tuple[str, str]]) -> "Program":
        parts = []
        spans = []
        line = 0
        for uri, text in cells:
            if not text.endswith("\n"):
                text += "\n"
            count = text.count("\n")
            spans.append(Span(uri, line, count))
            parts.append(text)
            line += count
        return cls("".join(parts), tuple(spans))

    def locate(self, line: int) -> tuple[str, int]:
        """Map a zero-based program line to (cell uri, zero-based cell line)."""
        for span in self.spans:
            if span.start <= line < span.start + span.lines:
                return span.uri, line - span.start
        last = self.spans[-1]
        return last.uri, max(0, min(line - last.start, last.lines - 1))

    def offset(self, uri: str) -> int:
        return next((span.start for span in self.spans if span.uri == uri), 0)


# How far a finding with no span reaches. A parse error is about the line,
# not about one token on it.
WHOLE_LINE = 200
SEVERITIES = {
    "error": lsp.DiagnosticSeverity.Error,
    # A hole is deliberate while the code is being written, so it informs
    # rather than shouting. `monty lint` still refuses the file.
    "hint": lsp.DiagnosticSeverity.Information,
}


def _diagnostic(found: analysis.Diag) -> lsp.Diagnostic:
    line = max(0, found.line - 1)
    end = WHOLE_LINE if found.end is None else max(1, found.end - 1)
    return lsp.Diagnostic(
        range=lsp.Range(
            start=lsp.Position(line=line, character=max(0, found.col - 1)),
            end=lsp.Position(line=line, character=end),
        ),
        message=found.message + (f" (try: {found.hint})" if found.hint else ""),
        severity=SEVERITIES[found.severity],
        source="monty",
    )


def _analyze(text: str):
    """Returns (lsp diagnostics, CheckResult or None)."""
    found, result = analysis.check(text)
    return [_diagnostic(item) for item in found], result


def _analyze_program(program: Program):
    """Returns (diagnostics per cell uri, CheckResult or None)."""
    diags, result = _analyze(program.source)
    per_cell = {span.uri: [] for span in program.spans}
    for diag in diags:
        uri, line = program.locate(diag.range.start.line)
        height = diag.range.end.line - diag.range.start.line
        per_cell[uri].append(
            lsp.Diagnostic(
                range=lsp.Range(
                    start=lsp.Position(line=line, character=diag.range.start.character),
                    end=lsp.Position(line=line + height, character=diag.range.end.character),
                ),
                message=diag.message,
                severity=diag.severity,
                source=diag.source,
            )
        )
    return per_cell, result


def _publish(ls: LanguageServer, uri: str):
    doc = ls.workspace.get_text_document(uri)
    diags, result = _analyze(doc.source)
    if result is not None:
        _last_good[uri] = result
    ls.publish_diagnostics(uri, diags)


def _notebook_program(ls: LanguageServer, notebook: lsp.NotebookDocument) -> Program:
    cells = []
    for cell in notebook.cells:
        doc = ls.workspace.text_documents.get(cell.document)
        if cell.kind == lsp.NotebookCellKind.Code and doc is not None:
            cells.append((cell.document, doc.source))
    return Program.from_cells(cells)


def _publish_notebook(ls: LanguageServer, notebook_uri: str):
    notebook = ls.workspace.get_notebook_document(notebook_uri=notebook_uri)
    if notebook is None:
        return
    program = _notebook_program(ls, notebook)
    previous = _programs.get(notebook_uri)
    _programs[notebook_uri] = program
    if previous is None:
        # The file may have been open as text a moment ago, and that text
        # document lingers without a close, so its diagnostics go here.
        ls.publish_diagnostics(notebook_uri, [])
    if not program.spans:
        return
    per_cell, result = _analyze_program(program)
    if result is not None:
        _last_good[notebook_uri] = result
    for uri, diags in per_cell.items():
        ls.publish_diagnostics(uri, diags)
    for span in previous.spans if previous else ():
        if span.uri not in per_cell:
            ls.publish_diagnostics(span.uri, [])


@server.feature(lsp.TEXT_DOCUMENT_DID_OPEN)
def did_open(ls: LanguageServer, params: lsp.DidOpenTextDocumentParams):
    _publish(ls, params.text_document.uri)


@server.feature(lsp.TEXT_DOCUMENT_DID_CHANGE)
def did_change(ls: LanguageServer, params: lsp.DidChangeTextDocumentParams):
    _publish(ls, params.text_document.uri)


@server.feature(lsp.TEXT_DOCUMENT_DID_CLOSE)
def did_close(ls: LanguageServer, params: lsp.DidCloseTextDocumentParams):
    _last_good.pop(params.text_document.uri, None)
    ls.publish_diagnostics(params.text_document.uri, [])


@server.feature(lsp.NOTEBOOK_DOCUMENT_DID_OPEN)
def notebook_did_open(ls: LanguageServer, params: lsp.DidOpenNotebookDocumentParams):
    _publish_notebook(ls, params.notebook_document.uri)


@server.feature(lsp.NOTEBOOK_DOCUMENT_DID_CHANGE)
def notebook_did_change(ls: LanguageServer, params: lsp.DidChangeNotebookDocumentParams):
    _publish_notebook(ls, params.notebook_document.uri)


@server.feature(lsp.NOTEBOOK_DOCUMENT_DID_CLOSE)
def notebook_did_close(ls: LanguageServer, params: lsp.DidCloseNotebookDocumentParams):
    uri = params.notebook_document.uri
    program = _programs.pop(uri, None)
    _last_good.pop(uri, None)
    closed = {cell.uri for cell in params.cell_text_documents}
    closed.update(span.uri for span in program.spans) if program else None
    for cell_uri in closed:
        ls.publish_diagnostics(cell_uri, [])


def _context(ls: LanguageServer, uri: str):
    """Return (analysis result, program or None, line offset) for a document.

    A notebook cell reads through its notebook's assembled program, so
    occurrence lines are program lines and the offset converts between them.
    """
    notebook = ls.workspace.get_notebook_document(cell_uri=uri)
    if notebook is None or notebook.uri not in _programs:
        return _last_good.get(uri), None, 0
    program = _programs[notebook.uri]
    return _last_good.get(notebook.uri), program, program.offset(uri)


def _occ_at(result, position: lsp.Position, offset: int = 0):
    if result is None:
        return None
    line, col = position.line + offset + 1, position.character + 1
    for occ in result.occs:
        if occ.line == line and occ.col <= col <= occ.end:
            return occ
    return None


def _doc_comment(source: str, def_line: int) -> str:
    """The documentation on the definition declared at that line. The parser
    already knows which `##` block belongs to which declaration, so nothing
    here re-reads the comments."""
    try:
        found = docs.definitions(parse(source))
    except MontyError:
        return ""
    for definition in found:
        if definition.line == def_line:
            return getattr(definition.node, "doc", None) or ""
    return ""


def _type_decl_source(name: str, t) -> str:
    """The declaration, expanded, one field per line for records."""
    if isinstance(t, AliasScheme):
        name = f"{name}[{', '.join(t.tyvars)}]"
        t = t.body

    if isinstance(t, RecordT) and t.fields:
        defaults = dict(t.defaults)
        lines = [f"type {name} = {{"]
        for field_name, field_type in t.fields:
            entry = f"  {field_name}: {pretty_type(field_type)}"
            if field_name in defaults:
                entry += f" = {pretty(defaults[field_name])}"
            lines.append(entry + ",")
        lines.append("}")
        return "\n".join(lines)
    return f"type {name} = {pretty_type(t)}"


def _word_at(line: str, character: int) -> str:
    for m in re.finditer(r"[A-Za-z_][A-Za-z0-9_]*", line):
        if m.start() <= character <= m.end():
            return m.group()
    for two in (line[max(character - 1, 0):character + 1], line[character:character + 2]):
        if two in OPERATOR_DOCS:
            return two
    ch = line[character] if character < len(line) else ""
    return ch if ch in OPERATOR_DOCS else ""


@server.feature(lsp.TEXT_DOCUMENT_HOVER)
def hover(ls: LanguageServer, params: lsp.HoverParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    result, program, offset = _context(ls, params.text_document.uri)
    occ = _occ_at(result, params.position, offset)
    if occ is not None:
        if occ.kind == "type":
            value = f"```monty\n{_type_decl_source(occ.name, occ.type)}\n```"
        else:
            names = getattr(result, "type_names", None)
            value = f"```monty\n{occ.name}: {pretty_type(occ.type, names=names)}\n```"
        source = program.source if program is not None else doc.source
        docstring = _doc_comment(source, occ.def_line)
        if docstring:
            value += f"\n\n{docstring}"
        return lsp.Hover(
            contents=lsp.MarkupContent(kind=lsp.MarkupKind.Markdown, value=value)
        )
    lines = doc.source.splitlines()
    if params.position.line >= len(lines):
        return None
    line = lines[params.position.line]
    word = _word_at(line, params.position.character)
    recv = _receiver_label(result, line[: params.position.character])
    text = (
        BUILTINS.get(word)
        or _method_doc(word, recv)
        or OPERATOR_DOCS.get(word)
    )
    if text is None and word in KEYWORDS:
        text = f"monty keyword `{word}`"
    if text is None:
        return None
    return lsp.Hover(
        contents=lsp.MarkupContent(kind=lsp.MarkupKind.Markdown, value=text)
    )


@server.feature(
    lsp.TEXT_DOCUMENT_SEMANTIC_TOKENS_FULL,
    lsp.SemanticTokensLegend(token_types=["type"], token_modifiers=[]),
)
def semantic_tokens(ls: LanguageServer, params: lsp.SemanticTokensParams):
    """Mark every type occurrence, so themes colour declared types the way
    they colour built-in ones, without the grammar's capitalisation guess."""
    doc = ls.workspace.get_text_document(params.text_document.uri)
    result, _, offset = _context(ls, params.text_document.uri)
    if result is None:
        return lsp.SemanticTokens(data=[])
    doc_lines = len(doc.source.splitlines()) or 1
    spots = sorted(
        (occ.line - 1 - offset, occ.col - 1, occ.end - occ.col)
        for occ in result.occs
        if occ.kind == "type" and 0 <= occ.line - 1 - offset < doc_lines
    )
    data = []
    prev_line, prev_col = 0, 0
    for line, col, length in spots:
        delta_line = line - prev_line
        delta_col = col - prev_col if delta_line == 0 else col
        data.extend([delta_line, delta_col, length, 0, 0])
        prev_line, prev_col = line, col
    return lsp.SemanticTokens(data=data)


def _definition_location(uri: str, program: Program | None, occ) -> lsp.Location:
    line = occ.def_line - 1
    if program is not None:
        uri, line = program.locate(line)
    rng = lsp.Range(
        start=lsp.Position(line=line, character=max(0, occ.def_col - 1)),
        end=lsp.Position(line=line, character=max(1, occ.def_end - 1)),
    )
    return lsp.Location(uri=uri, range=rng)


@server.feature(lsp.TEXT_DOCUMENT_DEFINITION)
def definition(ls: LanguageServer, params: lsp.DefinitionParams):
    result, program, offset = _context(ls, params.text_document.uri)
    occ = _occ_at(result, params.position, offset)
    if occ is None:
        return None
    return _definition_location(params.text_document.uri, program, occ)


# A definition's kind, as an outline and a completion list each spell it.
# A test names itself with a quoted string, so it belongs in an outline but
# never in a completion.
SYMBOL_KINDS = {
    "fn": lsp.SymbolKind.Function,
    "native fn": lsp.SymbolKind.Function,
    "type": lsp.SymbolKind.Struct,
    "native type": lsp.SymbolKind.Struct,
    "test": lsp.SymbolKind.Method,
    "let": lsp.SymbolKind.Variable,
}
COMPLETION_KINDS = {
    "fn": lsp.CompletionItemKind.Function,
    "native fn": lsp.CompletionItemKind.Function,
    "type": lsp.CompletionItemKind.Struct,
    "native type": lsp.CompletionItemKind.Struct,
    "let": lsp.CompletionItemKind.Variable,
}


def _declared_names(text: str):
    try:
        found = docs.definitions(parse(text))
    except MontyError:
        return []
    return [
        (definition.name, COMPLETION_KINDS[definition.kind])
        for definition in found
        if definition.kind in COMPLETION_KINDS
    ]


# Named arguments the builtins accept. Methods say theirs in signatures.py.
BUILTIN_NAMED = {
    "slider": {"value": "num", "step": "num", "label": "str"},
    "observe": {"sd": "num"},
}
METHOD_NAMED: dict = {}
for _sig in SIGNATURES.values():
    for _param in _sig.params:
        if _param.named_only:
            METHOD_NAMED.setdefault(_sig.name, {})[_param.name] = render(_param.type)


def _enclosing_call(before: str):
    """The call the cursor sits inside: (callee name, argument text so
    far), or None. Only the nearest bracket counts; inside a nested
    record or list literal, argument completion would be wrong."""
    stack = []
    in_str = False
    i = 0
    while i < len(before):
        ch = before[i]
        if in_str:
            if ch == "\\":
                i += 1
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch in "([{":
            name = None
            if ch == "(":
                m = re.search(r"([A-Za-z_][A-Za-z0-9_]*)\s*$", before[:i])
                name = m.group(1) if m else None
            stack.append((ch, name, i))
        elif ch in ")]}" and stack:
            stack.pop()
        i += 1
    if not stack:
        return None
    ch, name, pos = stack[-1]
    if ch != "(" or name is None:
        return None
    return name, before[pos + 1 :]


def _argument_position(arg_text: str) -> tuple[int, set, int]:
    """(active index, names already given, positions filled) for the
    argument text before the cursor."""
    depth = 0
    in_str = False
    segments = [""]
    i = 0
    while i < len(arg_text):
        ch = arg_text[i]
        if in_str:
            if ch == "\\":
                i += 1
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        elif ch == "," and depth == 0:
            segments.append("")
            i += 1
            continue
        segments[-1] += ch
        i += 1
    given = set()
    positional = 0
    for j, segment in enumerate(segments):
        complete = j < len(segments) - 1
        m = re.match(r"\s*([A-Za-z_][A-Za-z0-9_]*)\s*:", segment)
        if m:
            given.add(m.group(1))
        elif complete and segment.strip():
            positional += 1
    return len(segments) - 1, given, positional


def _callable_type(result, name: str):
    """The FnT for a name, preferring one that knows its parameter names."""
    best = None
    if result is not None:
        for occ in result.occs:
            if occ.name == name and isinstance(occ.type, FnT):
                if occ.type.names:
                    return occ.type
                best = best or occ.type
    return best


def _param_items(result, callee: str, arg_text: str) -> list:
    """Completion items for the named parameters still available."""
    _, given, positional = _argument_position(arg_text)
    items = []
    ft = _callable_type(result, callee)
    if ft is not None and ft.names:
        names = getattr(result, "type_names", None)
        for i, pname in enumerate(ft.names):
            if not pname or pname in given or i < positional:
                continue
            detail = pretty_type(ft.params[i], names=names)
            if i >= ft.required:
                detail += " = ..."
            items.append((pname, detail))
    for table in (BUILTIN_NAMED, METHOD_NAMED):
        for pname, detail in table.get(callee, {}).items():
            if pname not in given:
                items.append((pname, detail))
    return [
        lsp.CompletionItem(
            label=f"{pname}:",
            kind=lsp.CompletionItemKind.Field,
            detail=detail,
            insert_text=f"{pname}: ",
            sort_text=f"0{pname}",
        )
        for pname, detail in items
    ]


@server.feature(
    lsp.TEXT_DOCUMENT_COMPLETION,
    lsp.CompletionOptions(trigger_characters=[".", "(", ","]),
)
def completion(ls: LanguageServer, params: lsp.CompletionParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    lines = doc.source.splitlines()
    line = lines[params.position.line] if params.position.line < len(lines) else ""
    before = line[: params.position.character]
    result, program, _ = _context(ls, params.text_document.uri)
    if re.search(r"[\w)\]]\.\w*$", before):
        recv = _receiver_label(result, before)
        offered = [s for (r, _), s in SIGNATURES.items() if not recv or r == recv]
        items = [
            lsp.CompletionItem(
                label=sig.name,
                kind=lsp.CompletionItemKind.Method,
                detail=sig.render(),
                documentation=sig.doc,
            )
            for sig in offered
        ]
        return items
    plain = _plain_completions(doc, result, program)
    call = _enclosing_call(before)
    if call is not None:
        callee, arg_text = call
        param_items = _param_items(result, callee, arg_text)
        if param_items and re.search(r"[,(]\s*[A-Za-z_]*$", "(" + arg_text):
            return param_items + plain
    return plain


def _plain_completions(doc, result, program: Program | None) -> list:
    items = [
        lsp.CompletionItem(label=k, kind=lsp.CompletionItemKind.Keyword)
        for k in KEYWORDS
    ]
    items += [
        lsp.CompletionItem(
            label=name, kind=lsp.CompletionItemKind.Function, detail=doc_
        )
        for name, doc_ in BUILTINS.items()
    ]
    types_by_name = {}
    if result is not None:
        names = getattr(result, "type_names", None)
        for occ in result.occs:
            types_by_name.setdefault(occ.name, pretty_type(occ.type, names=names))
    source = program.source if program is not None else doc.source
    items += [
        lsp.CompletionItem(label=name, kind=kind, detail=types_by_name.get(name))
        for name, kind in _declared_names(source)
    ]
    return items


@server.feature(
    lsp.TEXT_DOCUMENT_SIGNATURE_HELP,
    lsp.SignatureHelpOptions(trigger_characters=["(", ","]),
)
def signature_help(ls: LanguageServer, params: lsp.SignatureHelpParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    lines = doc.source.splitlines()
    line = lines[params.position.line] if params.position.line < len(lines) else ""
    call = _enclosing_call(line[: params.position.character])
    if call is None:
        return None
    callee, arg_text = call
    result, _, _ = _context(ls, params.text_document.uri)
    ft = _callable_type(result, callee)
    if ft is None or not ft.names:
        builtin = BUILTINS.get(callee)
        if builtin is not None:
            return lsp.SignatureHelp(
                signatures=[lsp.SignatureInformation(label=builtin)],
                active_signature=0,
            )
        recv = _receiver_label(result, line[: params.position.character], callee)
        sigs = _method_sigs(callee, recv)
        if not sigs:
            return None
        return lsp.SignatureHelp(
            signatures=[
                lsp.SignatureInformation(
                    label=sig.render(),
                    documentation=sig.doc,
                    parameters=[
                        lsp.ParameterInformation(label=p.render()) for p in sig.params
                    ],
                )
                for sig in sigs
            ],
            active_signature=0,
        )
    names = getattr(result, "type_names", None)
    rendered = []
    for i, pname in enumerate(ft.names):
        text = f"{pname or '_'}: {pretty_type(ft.params[i], names=names)}"
        if i >= ft.required:
            text += " = ..."
        rendered.append(text)
    label = f"{callee}({', '.join(rendered)}) -> {pretty_type(ft.ret, names=names)}"
    index, _given, _positional = _argument_position(arg_text)
    active = index
    named_now = re.search(r"([A-Za-z_][A-Za-z0-9_]*)\s*:[^,]*$", arg_text)
    if named_now and named_now.group(1) in ft.names:
        active = ft.names.index(named_now.group(1))
    return lsp.SignatureHelp(
        signatures=[
            lsp.SignatureInformation(
                label=label,
                parameters=[lsp.ParameterInformation(label=r) for r in rendered],
            )
        ],
        active_signature=0,
        active_parameter=min(active, len(rendered) - 1) if rendered else None,
    )


@server.feature(lsp.TEXT_DOCUMENT_DOCUMENT_SYMBOL)
def document_symbols(ls: LanguageServer, params: lsp.DocumentSymbolParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    try:
        found = docs.definitions(parse(doc.source))
    except MontyError:
        return []
    out = []
    for definition in found:
        node = definition.node
        rng = lsp.Range(
            start=lsp.Position(line=node.line - 1, character=max(0, node.col - 1)),
            end=lsp.Position(line=node.line - 1, character=node.col - 1 + len(definition.name)),
        )
        out.append(
            lsp.DocumentSymbol(
                name=definition.name,
                kind=SYMBOL_KINDS[definition.kind],
                range=rng,
                selection_range=rng,
            )
        )
    return out


def main():
    server.start_io()
