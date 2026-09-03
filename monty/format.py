"""The canonical formatter for Monty source code."""

from . import ast as A
from .ast import last_line
from .cells import CELL_MARKER, parse_notebook
from .errors import MontyError
from .ffi import Callback, Struct
from .lexer import comments
from .parser import parse
from .types import RecordT, pretty_type, tyvar_source
from .values import Duration, pretty, string_source

RIGHT_ASSOC = {"??"}

COMPARISONS = ("==", "!=", "<", "<=", ">", ">=")

# Loosest binding first, one tier per method in the parser's expression
# chain. Only the order matters, so the table reads as that chain does.
TIERS = (
    ("|",),
    ("or",),
    ("and",),
    ("@",),
    ("not",),
    ("==", "!=", "<", "<=", ">", ">=", "in", "near"),
    ("^",),
    ("&",),
    ("??",),
    ("~",),
    ("to",),
    ("<<", ">>"),
    ("+", "-"),
    ("*", "/", "%"),
)

PRECEDENCE = {op: tier for tier, ops in enumerate(TIERS, 1) for op in ops}

UNARY = len(TIERS) + 1  # -x and ~x, tighter than any infix operator
ATOMIC = UNARY + 1  # a receiver, a call target or anything else that never needs brackets


def _number(value: float) -> str:
    return str(int(value)) if value.is_integer() else repr(value)


class Formatter:
    def __init__(self, source: str):
        self.comments = comments(source)
        self.blank_lines = {
            line_number
            for line_number, line in enumerate(source.splitlines(), 1)
            if not line.strip()
        }
        self.comment_index = 0
        self.lines: list[str] = []
        # The indent of the statement being written, for the three
        # expressions that break across lines and have to line their
        # continuations up with it.
        self.current_indent = 0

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

    def capture(self, statements: list, indent: int) -> list[str]:
        """The lines a block renders to, without writing them out. A match
        arm holds a block that sits inside a line the caller is still
        building, and the comment cursor has to keep moving with it."""
        held, self.lines = self.lines, []
        try:
            self.block(statements, indent)
            return self.lines
        finally:
            self.lines = held

    def braced(self, header: str, body: list, node, indent: int) -> None:
        """A statement whose body is a block. Comments between the last
        statement and the closing brace belong inside the block."""
        self.emit(header, indent)
        self.block(body, indent + 1)
        self.comments_before(node.end, indent + 1)
        self.emit("}", indent)

    def signature(self, name: str, params: list, tyvars, ret_ann, bounds=()) -> str:
        rendered = ", ".join(self.param_source(param) for param in params)
        generics = tyvar_source(tyvars, bounds)
        returns = f" -> {pretty_type(ret_ann)}" if ret_ann is not None else ""
        return f"{name}{generics}({rendered}){returns}"

    def fn_def(self, node, indent: int, inline_comment: str) -> None:
        head = "fn " + self.signature(
            node.name, node.params, node.tyvars, node.ret_ann, node.bounds
        )
        if node.arrow:
            value = self.expression(node.body[0].value)
            self.emit(f"{head} => {value}{inline_comment}", indent)
            return
        self.braced(f"{head} {{{inline_comment}", node.body, node, indent)

    def if_source(self, node, indent: int, inline_comment: str) -> None:
        self.emit(f"if {self.expression(node.cond)} {{{inline_comment}", indent)
        self.block(node.then, indent + 1)
        self.else_tail(node.other, indent)

    def for_source(self, node, indent: int, inline_comment: str) -> None:
        target = self.target_source(node.pattern, node.var)
        header = f"for {target} in {self.expression(node.iterable)} {{{inline_comment}"
        self.braced(header, node.body, node, indent)

    def while_source(self, node, indent: int, inline_comment: str) -> None:
        header = f"while {self.expression(node.cond)} {{{inline_comment}"
        self.braced(header, node.body, node, indent)

    def hook_source(self, node, indent: int, inline_comment: str) -> None:
        self.braced(f"{node.kind} {{{inline_comment}", node.body, node, indent)

    def foreign_source(self, node, indent: int, inline_comment: str) -> None:
        self.emit(f"foreign {string_source(node.lib)} {{{inline_comment}", indent)
        for decl in node.decls:
            self.emit(self.foreign_decl(decl), indent + 1)
        self.emit("}", indent)

    def native_fn_source(self, node) -> str:
        head = self.signature(node.name, node.params, node.tyvars, node.ret_ann, node.bounds)
        return f"native fn {head}"

    def test_def(self, node, indent: int, inline_comment: str) -> None:
        header = f"test {string_source(node.name)}"
        if node.cases is not None:
            target = self.target_source(node.pattern, node.var)
            prefix = f"{header} for {target} in "
            header = prefix + self.cases_source(node.cases, indent, indent * 2 + len(prefix))
        self.braced(f"{header} {{{inline_comment}", node.body, node, indent)

    def use_source(self, node) -> str:
        from .modules import default_alias  # modules loads a package through this layer

        text = f"use {string_source(node.path)}"
        if node.alias != default_alias(node.path):
            text += f" as {node.alias}"
        return text

    def assert_text(self, node) -> str:
        """assert fails { ... } carries a block, so only the plain form has
        a one-line spelling."""
        if node.body is not None:
            raise TypeError(f"cannot inline {type(node).__name__}")
        return f"assert {self.expression(node.expr)}"

    def assert_source(self, node, indent: int, inline_comment: str) -> None:
        if node.body is None:
            self.emit(f"{self.assert_text(node)}{inline_comment}", indent)
            return
        self.braced(f"assert fails {{{inline_comment}", node.body, node, indent)

    def target_source(self, pattern, var: str) -> str:
        """What a for loop or a parameterised test binds each round."""
        return self.pattern_source(pattern) if pattern is not None else var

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
        block = BLOCKS.get(type(node))
        if block is not None:
            block(self, node, indent, inline_comment)
            return
        line = LINES.get(type(node))
        if line is None:
            raise TypeError(f"cannot format statement {type(node).__name__}")
        self.emit(f"{line(self, node)}{inline_comment}", indent)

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

    def type_decl(self, node, indent: int, inline_comment: str) -> None:
        name = f"{node.name}[{', '.join(node.tyvars)}]" if node.tyvars else node.name
        t = node.type
        if isinstance(t, RecordT) and t.fields:
            self.emit(f"type {name} = {{{inline_comment}", indent)
            defaults = dict(t.defaults)
            for field_name, field_type in t.fields:
                line = f"{field_name}: {self.type_source(field_type)}"
                if field_name in defaults:
                    line += f" = {pretty(defaults[field_name])}"
                self.emit(line + ",", indent + 1)
            self.emit("}", indent)
        else:
            self.emit(f"type {name} = {self.type_source(t)}{inline_comment}", indent)

    def type_source(self, t) -> str:
        return pretty_type(t)

    def else_tail(self, other: list | None, indent: int) -> None:
        if other is None:
            self.emit("}", indent)
        elif len(other) == 1 and isinstance(other[0], A.If):
            nested = other[0]
            self.emit(f"}} else if {self.expression(nested.cond)} {{", indent)
            self.block(nested.then, indent + 1)
            self.else_tail(nested.other, indent)
        else:
            self.emit("} else {", indent)
            self.block(other, indent + 1)
            self.emit("}", indent)

    def expression(self, node, parent_precedence: int = 0, right: bool = False) -> str:
        graded = GRADED.get(type(node))
        if graded is not None:
            return graded(self, node, parent_precedence, right)
        plain = PLAIN.get(type(node))
        if plain is not None:
            return plain(self, node)
        raise TypeError(f"cannot format expression {type(node).__name__}")

    def grouped(self, text: str, precedence, parent_precedence, right: bool) -> str:
        """Brackets when the parent binds tighter, or when an equal-precedence
        operand sits on the side the operator does not associate towards."""
        if precedence < parent_precedence or (right and precedence == parent_precedence):
            return f"({text})"
        return text

    def operand(self, node, precedence, right: bool = False) -> str:
        """An operand of a comparison or a near, grouped if it is a range, as
        in (20 to 40) > 35. A range has to read as one value there."""
        if isinstance(node, A.Binary) and node.op == "to":
            return f"({self.expression(node)})"
        return self.expression(node, precedence, right)

    def unary_source(self, node, parent_precedence, right) -> str:
        precedence = UNARY if node.op in ("-", "~") else PRECEDENCE["not"]
        separator = " " if node.op == "not" else ""
        text = f"{node.op}{separator}{self.expression(node.operand, precedence)}"
        return f"({text})" if precedence < parent_precedence else text

    def near_source(self, node, parent_precedence, right) -> str:
        precedence = PRECEDENCE["near"]
        left = self.operand(node.left, precedence)
        text = f"{left} near {self.operand(node.right, precedence, right=True)}"
        if node.within is not None:
            text += f" within {self.expression(node.within, precedence, right=True)}"
        return self.grouped(text, precedence, parent_precedence, right)

    def binary_source(self, node, parent_precedence, right) -> str:
        precedence = PRECEDENCE[node.op]
        right_assoc = node.op in RIGHT_ASSOC
        if node.op == "@" and isinstance(node.left, (A.Binary, A.Near)):
            left = f"({self.expression(node.left)})"
        elif node.op in COMPARISONS:
            left = self.operand(node.left, precedence)
        else:
            # to does not chain, so an equal-precedence operand needs
            # parentheses on either side to parse back.
            left = self.expression(node.left, precedence, right=right_assoc or node.op == "to")
        right_text = self.expression(node.right, precedence, right=not right_assoc)
        return self.grouped(f"{left} {node.op} {right_text}", precedence, parent_precedence, right)

    def as_source(self, node, parent_precedence, right) -> str:
        marker = "as?" if node.optional else "as"
        text = f"{self.expression(node.expr, ATOMIC)} {marker} {self.type_source(node.type)}"
        return f"({text})" if parent_precedence >= ATOMIC else text

    def fstring_source(self, node) -> str:
        out = ['"']
        for kind, part in node.parts:
            if kind == "text":
                out.append(string_source(part.value)[1:-1])
            else:
                out.append("${" + self.expression(part) + "}")
        out.append('"')
        return "".join(out)

    def fn_expr(self, node) -> str:
        rendered = ", ".join(self.param_source(p) for p in node.params)
        returns = f" -> {pretty_type(node.ret_ann)}" if node.ret_ann is not None else ""
        if node.arrow:
            return f"fn({rendered}){returns} => {self.expression(node.body[0].value)}"
        body = " ".join(self.inline_statement(s) for s in node.body)
        return f"fn({rendered}){returns} {{ {body} }}"

    def list_source(self, node) -> str:
        """A literal the author broke stays broken, keeping the items on the
        lines they were written on. A table of data reads as a table, and no
        line budget can tell one from a list that merely got long."""
        if last_line(node) == node.line:
            return "[" + ", ".join(self.expression(item) for item in node.items) + "]"
        indent = self.current_indent
        self.current_indent = indent + 1
        pad = "  " * (indent + 1)
        rows = []
        for item in node.items:
            source = self.expression(item)
            if rows and item.line == rows[-1][0]:
                rows[-1][1].append(source)
            else:
                rows.append((item.line, [source]))
        self.current_indent = indent
        body = "\n".join(f"{pad}{', '.join(row)}," for _, row in rows)
        return "[\n" + body + f"\n{'  ' * indent}]"

    def record_source(self, node) -> str:
        inner = ", ".join(
            f"...{self.expression(value)}" if name is None
            else f"{name}: {self.expression(value)}"
            for name, value in node.fields
        )
        return "{" + inner + "}"

    def receiver(self, node) -> str:
        """What goes before a dot. A number literal reads its own dot, so
        3.twice() lexes as the number 3. and a name. Brackets are the only
        thing that keeps the two apart."""
        text = self.expression(node, ATOMIC)
        return f"({text})" if isinstance(node, A.Num) else text

    def method_source(self, node) -> str:
        if node.piped:
            return self.pipe_source(node, f"{self.receiver(node.obj)}.{node.name}")
        arguments = self.arguments(node.args, node.named)
        return f"{self.receiver(node.obj)}.{node.name}({arguments})"

    def pipe_source(self, node, target: str) -> str:
        """A chain the author broke stays broken, one step a line.

        A target written without brackets keeps none. They add nothing
        where there is no argument to hold, and a formatter that puts them
        back would make the shorter spelling unusable. Every step sits at
        the same indent, since a chain is a sequence rather than a nest."""
        subject, *rest = node.args
        arguments = self.arguments(rest, node.named)
        step = f"|> {target}" if node.piped == "bare" else f"|> {target}({arguments})"
        left = self.expression(subject, ATOMIC)
        if last_line(subject) == node.line:
            return f"{left} {step}"
        return f"{left}\n{'  ' * (self.current_indent + 1)}{step}"

    def slice_source(self, node) -> str:
        start = self.expression(node.start) if node.start is not None else ""
        stop = self.expression(node.stop) if node.stop is not None else ""
        return f"{self.expression(node.obj, ATOMIC)}[{start}:{stop}]"

    def pick_source(self, node) -> str:
        return f"{self.expression(node.obj, ATOMIC)}[{self.axis(node.x)}, {self.axis(node.y)}]"

    def axis(self, part) -> str:
        if not isinstance(part, A.Span):
            return self.expression(part)
        start = self.expression(part.start) if part.start is not None else ""
        stop = self.expression(part.stop) if part.stop is not None else ""
        return f"{start}:{stop}"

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
                body_lines = self.capture(arm.body, indent + 2)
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
        renderer = PATTERNS.get(type(pat))
        if renderer is None:
            raise TypeError(f"cannot format pattern {type(pat).__name__}")
        return renderer(self, pat)

    def literal_pattern(self, pat) -> str:
        if pat.kind == "bool":
            return "true" if pat.value else "false"
        if pat.kind == "str":
            return string_source(pat.value)
        if pat.kind == "dur":
            return Duration(pat.value).monty_repr()
        return _number(pat.value)

    def record_pattern(self, pat) -> str:
        parts = [
            name
            if isinstance(sub, A.PBind) and sub.name == name
            else f"{name}: {self.pattern_source(sub)}"
            for name, sub in pat.fields
        ]
        if pat.rest is not None:
            parts.append(f"...{pat.rest.name}")
        return "{" + ", ".join(parts) + "}"

    def tuple_pattern(self, pat) -> str:
        return "(" + ", ".join(self.pattern_source(sub) for sub in pat.items) + ")"

    def list_pattern(self, pat) -> str:
        parts = [self.pattern_source(sub) for sub in pat.items]
        if pat.rest is not None:
            parts.append(f"...{pat.rest.name}")
        return "[" + ", ".join(parts) + "]"

    def inline_statement(self, node) -> str:
        """A statement on one line, for anonymous fn bodies. A statement
        that holds a block has its own one-line spelling; the rest read the
        same either way."""
        render = INLINE.get(type(node)) or LINES.get(type(node))
        if render is None:
            raise TypeError(f"cannot inline {type(node).__name__}")
        return render(self, node)

    def inline_block(self, body: list) -> str:
        return " ".join(self.inline_statement(statement) for statement in body)

    def if_expr_source(self, node) -> str:
        text = f"if {self.expression(node.cond)} {{ {self.expression(node.then)} }} else "
        if isinstance(node.other, A.IfExpr):
            return text + self.if_expr_source(node.other)
        return text + f"{{ {self.expression(node.other)} }}"

    def inline_if(self, node) -> str:
        text = f"if {self.expression(node.cond)} {{ {self.inline_block(node.then)} }}"
        if node.other is not None:
            text += f" else {{ {self.inline_block(node.other)} }}"
        return text

    def inline_for(self, node) -> str:
        target = self.target_source(node.pattern, node.var)
        inner = self.inline_block(node.body)
        return f"for {target} in {self.expression(node.iterable)} {{ {inner} }}"

    def inline_while(self, node) -> str:
        return f"while {self.expression(node.cond)} {{ {self.inline_block(node.body)} }}"

    def let_source(self, node) -> str:
        annotation = f": {pretty_type(node.ann)}" if node.ann is not None else ""
        return f"let {node.name}{annotation} = {self.expression(node.value)}"

    def arguments(self, args: list, named: list) -> str:
        rendered = [self.expression(arg) for arg in args]
        rendered.extend(f"{name}: {self.expression(value)}" for name, value in named)
        return ", ".join(rendered)


# A statement that is one line, wherever it is written. The caller adds the
# indent and any trailing comment, so these are the only spelling of each.
LINES = {
    A.Let: Formatter.let_source,
    A.LetPattern: lambda self, node: (
        f"let {self.pattern_source(node.pattern)} = {self.expression(node.value)}"
    ),
    A.LetPair: lambda self, node: (
        f"let {node.first}, {node.second} = {self.expression(node.value)}"
    ),
    A.Assign: lambda self, node: (
        f"{self.expression(node.target)} = {self.expression(node.value)}"
    ),
    A.Break: lambda self, node: "break",
    A.Continue: lambda self, node: "continue",
    A.Return: lambda self, node: (
        "return" if node.value is None else f"return {self.expression(node.value)}"
    ),
    A.Yield: lambda self, node: f"yield {self.expression(node.value)}",
    A.NativeType: lambda self, node: f"native type {node.name}",
    A.NativeFn: Formatter.native_fn_source,
    A.Use: Formatter.use_source,
    A.ExprStmt: lambda self, node: self.expression(node.expr),
}

# A statement written across lines. Each writes its own, since where the
# comments and the closing brace go is part of the shape.
BLOCKS = {
    A.FnDef: Formatter.fn_def,
    A.If: Formatter.if_source,
    A.For: Formatter.for_source,
    A.While: Formatter.while_source,
    A.TypeDecl: Formatter.type_decl,
    A.TestDef: Formatter.test_def,
    A.Foreign: Formatter.foreign_source,
    A.Hook: Formatter.hook_source,
    A.Assert: Formatter.assert_source,
}

# The one-line spelling of a statement that otherwise holds a block.
INLINE = {
    A.If: Formatter.inline_if,
    A.For: Formatter.inline_for,
    A.While: Formatter.inline_while,
    A.Assert: Formatter.assert_text,
}

# An expression whose brackets depend on where it sits. Each takes the
# precedence of the operator above it and which side it sits on.
GRADED = {
    A.Unary: Formatter.unary_source,
    A.Near: Formatter.near_source,
    A.Binary: Formatter.binary_source,
    A.As: Formatter.as_source,
}

# Everything else. These carry their own brackets or need none.
PLAIN = {
    A.Num: lambda self, node: _number(node.value),
    A.Dur: lambda self, node: f"{_number(node.seconds)}s",
    A.Str: lambda self, node: string_source(node.value),
    A.Bool: lambda self, node: "true" if node.value else "false",
    A.Missing: lambda self, node: "missing",
    A.Hole: lambda self, node: "?",
    A.Name: lambda self, node: node.ident,
    A.FString: Formatter.fstring_source,
    A.FnExpr: Formatter.fn_expr,
    A.Match: Formatter.match_source,
    A.IfExpr: Formatter.if_expr_source,
    A.ListLit: Formatter.list_source,
    A.TupleLit: lambda self, node: "("
    + ", ".join(self.expression(item) for item in node.items)
    + ")",
    A.RecordLit: Formatter.record_source,
    A.Call: lambda self, node: (
        self.pipe_source(node, self.expression(node.fn, ATOMIC))
        if node.piped
        else f"{self.expression(node.fn, ATOMIC)}({self.arguments(node.args, node.named)})"
    ),
    A.Method: Formatter.method_source,
    A.Attr: lambda self, node: f"{self.receiver(node.obj)}.{node.name}",
    A.Index: lambda self, node: (
        f"{self.expression(node.obj, ATOMIC)}[{self.expression(node.index)}]"
    ),
    A.Slice: Formatter.slice_source,
    A.Pick: Formatter.pick_source,
}

PATTERNS = {
    A.PBind: lambda self, pat: pat.name,
    A.PWild: lambda self, pat: "_",
    A.PMissing: lambda self, pat: "missing",
    A.PLit: Formatter.literal_pattern,
    A.POr: lambda self, pat: " or ".join(
        self.pattern_source(option) for option in pat.options
    ),
    A.PRecord: Formatter.record_pattern,
    A.PList: Formatter.list_pattern,
    A.PTuple: Formatter.tuple_pattern,
}


def format_source(src: str) -> str:
    """Format a Monty program using the language's only supported style."""
    if any(CELL_MARKER.match(line) for line in src.splitlines()):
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
