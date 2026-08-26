"""The canonical formatter for Monty source code."""

import json
from dataclasses import fields, is_dataclass

from . import ast as A
from .cells import parse_notebook
from .errors import MontyError
from .parser import parse
from .types import pretty_type
from .values import Duration

RIGHT_ASSOC = {"??"}

PRECEDENCE = {
    "|": 0.5,
    "or": 1,
    "and": 2,
    "@": 3,
    "not": 4,
    "==": 5,
    "!=": 5,
    "<": 5,
    "<=": 5,
    ">": 5,
    ">=": 5,
    "in": 5,
    "near": 5,
    "??": 5.5,
    "~": 6,
    "to": 6.5,
    "+": 7,
    "-": 7,
    "*": 8,
    "/": 8,
    "%": 8,
}


def _number(value: float) -> str:
    return str(int(value)) if value.is_integer() else repr(value)


def _comments(src: str) -> list[tuple[int, str]]:
    """Return comments outside strings, retaining their source line."""
    comments = []
    in_string = False
    escaped = False
    for line_number, line in enumerate(src.splitlines(), 1):
        for index, char in enumerate(line):
            if in_string:
                if escaped:
                    escaped = False
                elif char == "\\":
                    escaped = True
                elif char == '"':
                    in_string = False
            elif char == '"':
                in_string = True
            elif char == "#":
                # Line-leading ## blocks are doc comments and live in the AST.
                if not (line[index : index + 2] == "##" and not line[:index].strip()):
                    comments.append((line_number, line[index:].rstrip()))
                break
    return comments


def _last_line(node) -> int:
    if not is_dataclass(node):
        return 0
    last = getattr(node, "line", 0)
    for field in fields(node):
        value = getattr(node, field.name)
        values = value if isinstance(value, list) else [value]
        for item in values:
            if isinstance(item, tuple):
                values = [*values, *item]
            elif is_dataclass(item):
                last = max(last, _last_line(item))
    return last


class Formatter:
    def __init__(self, source: str):
        self.comments = _comments(source)
        self.blank_lines = {
            line_number
            for line_number, line in enumerate(source.splitlines(), 1)
            if not line.strip()
        }
        self.comment_index = 0
        self.lines: list[str] = []

    current_indent = 0

    def emit(self, text: str, indent: int) -> None:
        self.lines.append("  " * indent + text)

    def blank_before(self, line: int) -> None:
        if line - 1 in self.blank_lines and self.lines and self.lines[-1]:
            self.lines.append("")

    def comments_before(self, line: int, indent: int) -> None:
        while (
            self.comment_index < len(self.comments)
            and self.comments[self.comment_index][0] < line
        ):
            comment_line, comment = self.comments[self.comment_index]
            self.blank_before(comment_line)
            self.emit(comment, indent)
            self.comment_index += 1

    def comment_at(self, line: int) -> str:
        if (
            self.comment_index < len(self.comments)
            and self.comments[self.comment_index][0] == line
        ):
            _, comment = self.comments[self.comment_index]
            self.comment_index += 1
            return f"  {comment}"
        return ""

    def program(self, statements: list) -> str:
        for statement in statements:
            self.statement(statement, 0)
        self.comments_before(10**10, 0)
        return "\n".join(self.lines).rstrip() + "\n"

    def block(self, statements: list, indent: int) -> None:
        for statement in statements:
            self.statement(statement, indent)

    def statement(self, node, indent: int) -> None:
        self.current_indent = indent
        doc = getattr(node, "doc", None)
        anchor = node.doc_line if doc is not None else node.line
        self.comments_before(anchor, indent)
        self.blank_before(anchor)
        if doc is not None:
            for line in doc.split("\n"):
                self.emit(f"## {line}".rstrip(), indent)
        inline_comment = self.comment_at(node.line)

        match node:
            case A.Let(name=name, value=value, ann=ann):
                annotation = f": {pretty_type(ann)}" if ann is not None else ""
                self.emit(f"let {name}{annotation} = {self.expression(value)}{inline_comment}", indent)
            case A.LetPattern(pattern=pattern, value=value):
                self.emit(
                    f"let {self.pattern_source(pattern)} = {self.expression(value)}{inline_comment}",
                    indent,
                )
            case A.LetPair(first=first, second=second, value=value):
                self.emit(
                    f"let {first}, {second} = {self.expression(value)}{inline_comment}",
                    indent,
                )
            case A.Assign(target=target, value=value):
                self.emit(
                    f"{self.expression(target)} = {self.expression(value)}{inline_comment}",
                    indent,
                )
            case A.FnDef(name=name, params=params, body=body, ret_ann=ret_ann, tyvars=tyvars):
                rendered_params = ", ".join(self.param_source(param) for param in params)
                generics = f"[{', '.join(tyvars)}]" if tyvars else ""
                returns = f" -> {pretty_type(ret_ann)}" if ret_ann is not None else ""
                if node.arrow:
                    value = self.expression(body[0].value)
                    self.emit(
                        f"fn {name}{generics}({rendered_params}){returns} => {value}{inline_comment}",
                        indent,
                    )
                    return
                self.emit(
                    f"fn {name}{generics}({rendered_params}){returns} {{{inline_comment}", indent
                )
                self.block(body, indent + 1)
                self.comments_before(_last_line(node) + 1, indent + 1)
                self.emit("}", indent)
            case A.If(cond=cond, then=then, other=other):
                self.emit(f"if {self.expression(cond)} {{{inline_comment}", indent)
                self.block(then, indent + 1)
                if other is None:
                    self.emit("}", indent)
                elif len(other) == 1 and isinstance(other[0], A.If):
                    nested = other[0]
                    self.emit(f"}} else if {self.expression(nested.cond)} {{", indent)
                    self.block(nested.then, indent + 1)
                    self._else_tail(nested.other, indent)
                else:
                    self.emit("} else {", indent)
                    self.block(other, indent + 1)
                    self.emit("}", indent)
            case A.For(var=var, iterable=iterable, body=body, pattern=pattern):
                target = self.pattern_source(pattern) if pattern is not None else var
                self.emit(f"for {target} in {self.expression(iterable)} {{{inline_comment}", indent)
                self.block(body, indent + 1)
                self.comments_before(_last_line(node) + 1, indent + 1)
                self.emit("}", indent)
            case A.Break():
                self.emit(f"break{inline_comment}", indent)
            case A.While(cond=cond, body=body):
                self.emit(f"while {self.expression(cond)} {{{inline_comment}", indent)
                self.block(body, indent + 1)
                self.comments_before(_last_line(node) + 1, indent + 1)
                self.emit("}", indent)
            case A.Return(value=value):
                suffix = f" {self.expression(value)}" if value is not None else ""
                self.emit(f"return{suffix}{inline_comment}", indent)
            case A.Yield(value=value):
                self.emit(f"yield {self.expression(value)}{inline_comment}", indent)
            case A.TypeDecl(name=name, type=t, tyvars=tyvars):
                if tyvars:
                    name = f"{name}[{', '.join(tyvars)}]"
                self.type_decl(name, t, indent, inline_comment)
            case A.TestDef(name=name, body=body, var=var, pattern=pattern, cases=cases):
                header = f"test {json.dumps(name, ensure_ascii=False)}"
                if cases is not None:
                    target = self.pattern_source(pattern) if pattern is not None else var
                    prefix = f"{header} for {target} in "
                    header = prefix + self.cases_source(
                        cases, indent, indent * 2 + len(prefix)
                    )
                self.emit(f"{header} {{{inline_comment}", indent)
                self.block(body, indent + 1)
                self.comments_before(_last_line(node) + 1, indent + 1)
                self.emit("}", indent)
            case A.Foreign(lib=lib, decls=decls):
                self.emit(f"foreign {json.dumps(lib)} {{{inline_comment}", indent)
                for decl in decls:
                    self.emit(self.foreign_decl(decl), indent + 1)
                self.emit("}", indent)
            case A.NativeType(name=name):
                self.emit(f"native type {name}{inline_comment}", indent)
            case A.NativeFn(name=name, params=params, ret_ann=ret_ann, tyvars=tyvars):
                rendered = ", ".join(self.param_source(param) for param in params)
                generics = f"[{', '.join(tyvars)}]" if tyvars else ""
                returns = f" -> {pretty_type(ret_ann)}" if ret_ann is not None else ""
                self.emit(
                    f"native fn {name}{generics}({rendered}){returns}{inline_comment}",
                    indent,
                )
            case A.Use(path=spec, alias=alias):
                from .modules import default_alias

                text = f"use {json.dumps(spec, ensure_ascii=False)}"
                if alias != default_alias(spec):
                    text += f" as {alias}"
                self.emit(f"{text}{inline_comment}", indent)
            case A.Hook(kind=kind, body=body):
                self.emit(f"{kind} {{{inline_comment}", indent)
                self.block(body, indent + 1)
                self.comments_before(_last_line(node) + 1, indent + 1)
                self.emit("}", indent)
            case A.Assert(expr=expr, body=body):
                if body is None:
                    self.emit(f"assert {self.expression(expr)}{inline_comment}", indent)
                else:
                    self.emit(f"assert fails {{{inline_comment}", indent)
                    self.block(body, indent + 1)
                    self.comments_before(_last_line(node) + 1, indent + 1)
                    self.emit("}", indent)
            case A.ExprStmt(expr=expr):
                self.emit(f"{self.expression(expr)}{inline_comment}", indent)
            case _:
                raise TypeError(f"cannot format statement {type(node).__name__}")

    def foreign_decl(self, decl) -> str:
        if isinstance(decl, A.ForeignStruct):
            fields = ", ".join(f"{n}: {k}" for n, k in decl.fields)
            return f"struct {decl.name} {{{fields}}}"
        params = ", ".join(
            f"{name}: {self.c_type(spec)}" if name else self.c_type(spec)
            for name, spec in decl.params
        )
        returns = "" if decl.ret == "nil" else f" -> {self.c_type(decl.ret)}"
        return f"fn {decl.name}({params}){returns}"

    def c_type(self, spec) -> str:
        from .ffi import Callback, Struct

        if isinstance(spec, Struct):
            return spec.name
        if isinstance(spec, Callback):
            inner = ", ".join(self.c_type(p) for p in spec.params)
            tail = "" if spec.ret == "nil" else f" -> {self.c_type(spec.ret)}"
            return f"fn({inner}){tail}"
        return spec

    def cases_source(self, cases, indent: int, used: int = 0) -> str:
        """A case table is the one list that routinely outgrows a line, so
        it breaks one case per line rather than running off the screen. The
        budget counts the whole header, not just the list."""
        inline = self.expression(cases)
        if not isinstance(cases, A.ListLit) or used + len(inline) <= 80:
            return inline
        pad = "  " * (indent + 1)
        rendered = ",\n".join(f"{pad}{self.expression(item)}" for item in cases.items)
        return "[\n" + rendered + f",\n{'  ' * indent}]"

    def type_decl(self, name: str, t, indent: int, inline_comment: str) -> None:
        from .types import RecordT

        if isinstance(t, RecordT) and t.fields:
            self.emit(f"type {name} = {{{inline_comment}", indent)
            defaults = dict(t.defaults)
            for field_name, field_type in t.fields:
                line = f"{field_name}: {self.type_source(field_type)}"
                if field_name in defaults:
                    from .values import pretty

                    line += f" = {pretty(defaults[field_name])}"
                self.emit(line + ",", indent + 1)
            self.emit("}", indent)
        else:
            self.emit(f"type {name} = {self.type_source(t)}{inline_comment}", indent)

    def type_source(self, t) -> str:
        return pretty_type(t)

    def _else_tail(self, other: list | None, indent: int) -> None:
        if other is None:
            self.emit("}", indent)
        elif len(other) == 1 and isinstance(other[0], A.If):
            nested = other[0]
            self.emit(f"}} else if {self.expression(nested.cond)} {{", indent)
            self.block(nested.then, indent + 1)
            self._else_tail(nested.other, indent)
        else:
            self.emit("} else {", indent)
            self.block(other, indent + 1)
            self.emit("}", indent)

    def expression(self, node, parent_precedence: int = 0, right: bool = False) -> str:
        if isinstance(node, A.Num):
            return _number(node.value)
        if isinstance(node, A.Dur):
            return f"{_number(node.seconds)}s"
        if isinstance(node, A.Str):
            return json.dumps(node.value, ensure_ascii=False)
        if isinstance(node, A.FString):
            out = ['f"']
            for kind, part in node.parts:
                if kind == "text":
                    escaped = json.dumps(part.value, ensure_ascii=False)[1:-1]
                    out.append(escaped.replace("{", "{{").replace("}", "}}"))
                else:
                    out.append("{" + self.expression(part) + "}")
            out.append('"')
            return "".join(out)
        if isinstance(node, A.FnExpr):
            rendered = ", ".join(self.param_source(p) for p in node.params)
            returns = f" -> {pretty_type(node.ret_ann)}" if node.ret_ann is not None else ""
            if node.arrow:
                return f"fn({rendered}){returns} => {self.expression(node.body[0].value)}"
            body = " ".join(self.inline_statement(s) for s in node.body)
            return f"fn({rendered}){returns} {{ {body} }}"
        if isinstance(node, A.Bool):
            return "true" if node.value else "false"
        if isinstance(node, A.Missing):
            return "missing"
        if isinstance(node, A.Name):
            return node.ident
        if isinstance(node, A.ListLit):
            return "[" + ", ".join(self.expression(item) for item in node.items) + "]"
        if isinstance(node, A.RecordLit):
            inner = ", ".join(
                f"...{self.expression(value)}" if name is None
                else f"{name}: {self.expression(value)}"
                for name, value in node.fields
            )
            return "{" + inner + "}"
        if isinstance(node, A.Unary):
            precedence = 9 if node.op == "-" else PRECEDENCE["not"]
            separator = " " if node.op == "not" else ""
            text = f"{node.op}{separator}{self.expression(node.operand, precedence)}"
            return f"({text})" if precedence < parent_precedence else text
        if isinstance(node, A.Match):
            return self.match_source(node)
        if isinstance(node, A.Near):
            precedence = PRECEDENCE["near"]
            left = self.expression(node.left, precedence)
            # A range next to near stays grouped: (20 to 40) near 30.
            if isinstance(node.left, A.Binary) and node.left.op == "to":
                left = f"({self.expression(node.left)})"
            right_text = self.expression(node.right, precedence, right=True)
            if isinstance(node.right, A.Binary) and node.right.op == "to":
                right_text = f"({self.expression(node.right)})"
            text = f"{left} near {right_text}"
            if node.within is not None:
                text += f" within {self.expression(node.within, precedence, right=True)}"
            needs_parens = precedence < parent_precedence or (right and precedence == parent_precedence)
            return f"({text})" if needs_parens else text
        if isinstance(node, A.Binary):
            precedence = PRECEDENCE[node.op]
            right_assoc = node.op in RIGHT_ASSOC
            # to does not chain, so an equal-precedence operand needs
            # parentheses on either side to parse back.
            left = self.expression(node.left, precedence, right=right_assoc or node.op == "to")
            if node.op == "@" and isinstance(node.left, (A.Binary, A.Near)):
                left = f"({self.expression(node.left)})"
            # A range next to a comparison stays grouped: (20 to 40) > 35.
            if node.op in ("==", "!=", "<", "<=", ">", ">="):
                if isinstance(node.left, A.Binary) and node.left.op == "to":
                    left = f"({self.expression(node.left)})"
                if isinstance(node.right, A.Binary) and node.right.op == "to":
                    right_text = f"({self.expression(node.right)})"
            right_text = self.expression(node.right, precedence, right=not right_assoc)
            text = f"{left} {node.op} {right_text}"
            needs_parens = precedence < parent_precedence or (right and precedence == parent_precedence)
            return f"({text})" if needs_parens else text
        if isinstance(node, A.As):
            marker = "as?" if node.optional else "as"
            text = f"{self.expression(node.expr, 10)} {marker} {self.type_source(node.type)}"
            return f"({text})" if parent_precedence > 9 else text
        if isinstance(node, A.Sift):
            text = f"{self.expression(node.expr, 10)} @ {self.type_source(node.type)}"
            return f"({text})" if parent_precedence > 9 else text
        if isinstance(node, A.Call):
            return f"{self.expression(node.fn, 10)}({self.arguments(node.args, node.named)})"
        if isinstance(node, A.Method):
            return (
                f"{self.expression(node.obj, 10)}.{node.name}"
                f"({self.arguments(node.args, node.named)})"
            )
        if isinstance(node, A.Attr):
            return f"{self.expression(node.obj, 10)}.{node.name}"
        if isinstance(node, A.Index):
            return f"{self.expression(node.obj, 10)}[{self.expression(node.index)}]"
        if isinstance(node, A.Slice):
            start = self.expression(node.start) if node.start is not None else ""
            stop = self.expression(node.stop) if node.stop is not None else ""
            return f"{self.expression(node.obj, 10)}[{start}:{stop}]"
        raise TypeError(f"cannot format expression {type(node).__name__}")

    def param_source(self, param) -> str:
        if param.pattern is not None:
            return f"{self.pattern_source(param.pattern)}: {pretty_type(param.ann)}"
        text = param.name
        if param.ann is not None:
            text += f": {pretty_type(param.ann)}"
        if param.default is not None:
            text += f" = {self.expression(param.default)}"
        return text

    def match_source(self, node: A.Match) -> str:
        indent = self.current_indent
        heads = []
        for arm in node.arms:
            head = self.pattern_source(arm.pattern)
            if arm.guard is not None:
                head += f" if {self.expression(arm.guard)}"
            heads.append(head)
        width = max(len(head) for head in heads)
        rendered = [f"match {self.expression(node.subject)} {{"]
        for arm, head in zip(node.arms, heads):
            self.current_indent = indent
            if isinstance(arm.body, list):
                saved = self.lines
                self.lines = []
                for inner in arm.body:
                    self.statement(inner, indent + 2)
                body_lines = self.lines
                self.lines = saved
                rendered.append("  " * (indent + 1) + f"{head.ljust(width)} => {{")
                rendered.extend(body_lines)
                rendered.append("  " * (indent + 1) + "}")
            else:
                body = self.expression(arm.body)
                rendered.append("  " * (indent + 1) + f"{head.ljust(width)} => {body}")
        rendered.append("  " * indent + "}")
        self.current_indent = indent
        return "\n".join(rendered)

    def pattern_source(self, pat) -> str:
        if isinstance(pat, A.PBind):
            return pat.name
        if isinstance(pat, A.PWild):
            return "_"
        if isinstance(pat, A.PMissing):
            return "missing"
        if isinstance(pat, A.PLit):
            if pat.kind == "bool":
                return "true" if pat.value else "false"
            if pat.kind == "str":
                return json.dumps(pat.value, ensure_ascii=False)
            if pat.kind == "dur":
                return Duration(pat.value).monty_repr()
            return _number(pat.value)
        if isinstance(pat, A.POr):
            return " or ".join(self.pattern_source(option) for option in pat.options)
        if isinstance(pat, A.PRecord):
            parts = []
            for fname, sub in pat.fields:
                if isinstance(sub, A.PBind) and sub.name == fname:
                    parts.append(fname)
                else:
                    parts.append(f"{fname}: {self.pattern_source(sub)}")
            if pat.rest is not None:
                parts.append(f"...{pat.rest.name}")
            return "{" + ", ".join(parts) + "}"
        if isinstance(pat, A.PList):
            parts = [self.pattern_source(sub) for sub in pat.items]
            if pat.rest is not None:
                parts.append(f"...{pat.rest.name}")
            return "[" + ", ".join(parts) + "]"
        raise TypeError(f"cannot format pattern {type(pat).__name__}")

    def inline_statement(self, node) -> str:
        """A statement on one line, for anonymous fn bodies."""
        match node:
            case A.Let(name=name, value=value, ann=ann):
                annotation = f": {pretty_type(ann)}" if ann is not None else ""
                return f"let {name}{annotation} = {self.expression(value)}"
            case A.Assign(target=target, value=value):
                return f"{self.expression(target)} = {self.expression(value)}"
            case A.Return(value=value):
                return f"return {self.expression(value)}" if value is not None else "return"
            case A.Yield(value=value):
                return f"yield {self.expression(value)}"
            case A.Assert(expr=expr, body=body) if body is None:
                return f"assert {self.expression(expr)}"
            case A.ExprStmt(expr=expr):
                return self.expression(expr)
            case A.If(cond=cond, then=then, other=other):
                text = f"if {self.expression(cond)} {{ "
                text += " ".join(self.inline_statement(s) for s in then) + " }"
                if other is not None:
                    text += " else { " + " ".join(self.inline_statement(s) for s in other) + " }"
                return text
            case A.For(var=var, iterable=iterable, body=body, pattern=pattern):
                target = self.pattern_source(pattern) if pattern is not None else var
                inner = " ".join(self.inline_statement(s) for s in body)
                return f"for {target} in {self.expression(iterable)} {{ {inner} }}"
            case A.While(cond=cond, body=body):
                inner = " ".join(self.inline_statement(s) for s in body)
                return f"while {self.expression(cond)} {{ {inner} }}"
            case A.Break():
                return "break"
        raise TypeError(f"cannot inline {type(node).__name__}")

    def arguments(self, args: list, named: list) -> str:
        rendered = [self.expression(arg) for arg in args]
        rendered.extend(f"{name}: {self.expression(value)}" for name, value in named)
        return ", ".join(rendered)


def format_source(src: str) -> str:
    """Format a Monty program using the language's only supported style."""
    if any(line.lstrip().startswith("# %%") for line in src.splitlines()):
        document = parse_notebook(src)
        replacements = []
        for cell in document.cells:
            if cell.kind != "code":
                continue
            try:
                formatted = Formatter(cell.source).program(parse(cell.source))
            except MontyError as error:
                # A cell parses in isolation, so its lines restart at one;
                # the reader has the whole file open.
                if error.line:
                    error.line += cell.start_line - 1
                raise
            replacements.append((cell.content_start, cell.content_end, formatted))
        for start, end, formatted in reversed(replacements):
            src = src[:start] + formatted + src[end:]
        return src
    return Formatter(src).program(parse(src))
