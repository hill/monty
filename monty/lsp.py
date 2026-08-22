"""Language server for monty. Diagnostics, hover types, completion and
go-to-definition all come from the real parser and checker."""

import re

from lsprotocol import types as lsp
from pygls.server import LanguageServer

from . import ast as A
from .check import Checker
from .errors import MontyError
from .parser import parse
from .types import pretty_type

KEYWORDS = ["let", "fn", "if", "else", "for", "in", "return", "and", "or", "not",
            "true", "false", "missing"]

BUILTINS = {
    "print": "print(values...) writes to stdout",
    "len": "len(list | string | record) -> num",
    "range": "range(n) or range(a, b) -> list of nums",
    "files": 'files("photos/*.jpg") -> list[str]',
    "image": 'image("path.jpg") -> Image',
    "audio": 'audio("path.m4a") -> Audio',
    "video": 'video("path.mp4") -> Video',
    "gauss": "gauss(mu, sigma) -> Dist[num]",
    "uniform": "uniform(a, b) -> Dist[num]",
    "bernoulli": "bernoulli(p) -> Dist[bool]",
    "choice": "choice(list[T]) -> Dist[T]",
    "sample": "sample(Dist[T]) -> T",
    "mean": "mean(Dist[num]) -> num",
    "sd": "sd(Dist[num]) -> num",
    "p": "p(Dist[bool]) -> num in [0, 1]; p(x | y) is conditional probability",
    "prob": "Compatibility alias for p(Dist[bool])",
    "given": "given(Dist[T], Dist[bool]) -> Dist[T], conditioned by rejection",
    "hist": "hist(Dist[T]) -> View",
    "boxplot": "boxplot(Dist[num]) -> View",
    "density": "density(Dist[num]) -> View",
    "slider": 'slider(min, max, value: 0.5, label: "Value") -> num',
    "seed": "seed(n) reseeds the sampler",
    "sum": "sum(list[num]) -> num",
    "min": "min(list[num]) or min(a, b) -> num",
    "max": "max(list[num]) or max(a, b) -> num",
    "abs": "abs(num | Dist[num])",
    "round": "round(num | Dist[num])",
    "floor": "floor(num | Dist[num])",
    "str": "str(value) -> str",
    "num": "num(str | num) -> num",
}

METHODS = {
    "text": "media.text(), OCR string for images, Transcript for audio and video",
    "find": 'media.find("query"), regions, timestamps or clips with evidence',
    "count": 'img.count("query") -> Dist[num], built from detector confidence',
    "describe": "media.describe() -> str, via the local VLM",
    "ask": 'media.ask("question") -> str, or img.ask({field: "num"}) for extraction',
    "frames": "video.frames(every: 2s) -> list[Image]",
    "map": "list[T].map(fn(T) -> U) -> list[U]",
    "filter": "list[T].filter(fn(T) -> bool) -> list[T]",
}

OPERATOR_DOCS = {
    "~": "similarity: media ~ \"text\" -> num in about [0, 1]",
    "@": "confidence: evidence @ 0.9 -> bool, or regions @ 0.9 -> filtered list",
}

server = LanguageServer("monty-lsp", "0.1.0")

# Last good analysis per URI, so hover survives a mid-edit parse error.
_last_good: dict[str, object] = {}


def _analyze(text: str):
    """Returns (lsp diagnostics, CheckResult or None)."""
    try:
        stmts = parse(text)
    except MontyError as e:
        line = max(0, (e.line or 1) - 1)
        msg = e.message + (f" (try: {e.hint})" if e.hint else "")
        diag = lsp.Diagnostic(
            range=lsp.Range(
                start=lsp.Position(line=line, character=0),
                end=lsp.Position(line=line, character=200),
            ),
            message=msg,
            severity=lsp.DiagnosticSeverity.Error,
            source="monty",
        )
        return [diag], None
    result = Checker().check_program(stmts)
    diags = [
        lsp.Diagnostic(
            range=lsp.Range(
                start=lsp.Position(line=d.line - 1, character=max(0, d.col - 1)),
                end=lsp.Position(line=d.line - 1, character=max(1, d.end - 1)),
            ),
            message=d.message + (f" (try: {d.hint})" if d.hint else ""),
            severity=lsp.DiagnosticSeverity.Error,
            source="monty",
        )
        for d in result.diags
    ]
    return diags, result


def _publish(ls: LanguageServer, uri: str):
    doc = ls.workspace.get_text_document(uri)
    diags, result = _analyze(doc.source)
    if result is not None:
        _last_good[uri] = result
    ls.publish_diagnostics(uri, diags)


@server.feature(lsp.TEXT_DOCUMENT_DID_OPEN)
def did_open(ls: LanguageServer, params: lsp.DidOpenTextDocumentParams):
    _publish(ls, params.text_document.uri)


@server.feature(lsp.TEXT_DOCUMENT_DID_CHANGE)
def did_change(ls: LanguageServer, params: lsp.DidChangeTextDocumentParams):
    _publish(ls, params.text_document.uri)


def _occ_at(uri: str, position: lsp.Position):
    result = _last_good.get(uri)
    if result is None:
        return None
    line, col = position.line + 1, position.character + 1
    for occ in result.occs:
        if occ.line == line and occ.col <= col <= occ.end:
            return occ
    return None


def _word_at(line: str, character: int) -> str:
    for m in re.finditer(r"[A-Za-z_][A-Za-z0-9_]*", line):
        if m.start() <= character <= m.end():
            return m.group()
    ch = line[character] if character < len(line) else ""
    return ch if ch in OPERATOR_DOCS else ""


@server.feature(lsp.TEXT_DOCUMENT_HOVER)
def hover(ls: LanguageServer, params: lsp.HoverParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    occ = _occ_at(params.text_document.uri, params.position)
    if occ is not None:
        value = f"```monty\n{occ.name}: {pretty_type(occ.type)}\n```"
        return lsp.Hover(
            contents=lsp.MarkupContent(kind=lsp.MarkupKind.Markdown, value=value)
        )
    lines = doc.source.splitlines()
    if params.position.line >= len(lines):
        return None
    word = _word_at(lines[params.position.line], params.position.character)
    text = BUILTINS.get(word) or METHODS.get(word) or OPERATOR_DOCS.get(word)
    if text is None and word in KEYWORDS:
        text = f"monty keyword `{word}`"
    if text is None:
        return None
    return lsp.Hover(
        contents=lsp.MarkupContent(kind=lsp.MarkupKind.Markdown, value=text)
    )


@server.feature(lsp.TEXT_DOCUMENT_DEFINITION)
def definition(ls: LanguageServer, params: lsp.DefinitionParams):
    occ = _occ_at(params.text_document.uri, params.position)
    if occ is None:
        return None
    rng = lsp.Range(
        start=lsp.Position(line=occ.def_line - 1, character=max(0, occ.def_col - 1)),
        end=lsp.Position(line=occ.def_line - 1, character=max(1, occ.def_end - 1)),
    )
    return lsp.Location(uri=params.text_document.uri, range=rng)


def _declared_names(text: str):
    out = []
    try:
        stmts = parse(text)
    except MontyError:
        return out
    for stmt in stmts:
        if isinstance(stmt, A.Let):
            out.append((stmt.name, lsp.CompletionItemKind.Variable))
        elif isinstance(stmt, A.FnDef):
            out.append((stmt.name, lsp.CompletionItemKind.Function))
    return out


@server.feature(
    lsp.TEXT_DOCUMENT_COMPLETION,
    lsp.CompletionOptions(trigger_characters=["."]),
)
def completion(ls: LanguageServer, params: lsp.CompletionParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    lines = doc.source.splitlines()
    line = lines[params.position.line] if params.position.line < len(lines) else ""
    before = line[: params.position.character]
    if re.search(r"[\w)\]]\.\w*$", before):
        return [
            lsp.CompletionItem(
                label=name,
                kind=lsp.CompletionItemKind.Method,
                detail=doc_,
            )
            for name, doc_ in METHODS.items()
        ]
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
    result = _last_good.get(params.text_document.uri)
    types_by_name = {}
    if result is not None:
        for occ in result.occs:
            types_by_name.setdefault(occ.name, pretty_type(occ.type))
    items += [
        lsp.CompletionItem(label=name, kind=kind, detail=types_by_name.get(name))
        for name, kind in _declared_names(doc.source)
    ]
    return items


@server.feature(lsp.TEXT_DOCUMENT_DOCUMENT_SYMBOL)
def document_symbols(ls: LanguageServer, params: lsp.DocumentSymbolParams):
    doc = ls.workspace.get_text_document(params.text_document.uri)
    out = []
    try:
        stmts = parse(doc.source)
    except MontyError:
        return out
    for stmt in stmts:
        if isinstance(stmt, (A.Let, A.FnDef)):
            rng = lsp.Range(
                start=lsp.Position(line=stmt.line - 1, character=max(0, stmt.col - 1)),
                end=lsp.Position(line=stmt.line - 1, character=stmt.col - 1 + len(stmt.name)),
            )
            out.append(
                lsp.DocumentSymbol(
                    name=stmt.name,
                    kind=lsp.SymbolKind.Function
                    if isinstance(stmt, A.FnDef)
                    else lsp.SymbolKind.Variable,
                    range=rng,
                    selection_range=rng,
                )
            )
    return out


def main():
    server.start_io()
