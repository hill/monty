from . import ast as A
from . import types as T
from .errors import MontyError
from .ffi import Callback, Struct
from .lexer import Token, lex
from .values import Duration

TYPE_NAMES = {
    "num": T.NUM, "str": T.STR, "bool": T.BOOL, "dur": T.DUR, "nil": T.NIL,
    "View": T.VIEW, "Json": T.JSONT, "Colour": T.COLOUR,
    "ptr": T.PTR, "cell": T.CELL, "Socket": T.SOCKET,
    "Image": T.IMAGE, "Region": T.REGION, "Audio": T.AUDIO,
    "Transcript": T.TRANSCRIPT, "Video": T.VIDEO, "Clip": T.CLIP,
}


class Parser:
    def __init__(self, toks: list[Token]):
        self.toks = toks
        self.pos = 0
        self.depth = 0  # block nesting, so `test` can be refused below the top level
        self.loops = 0  # loop nesting, so `break` can be refused outside one
        # The line of the `}` that closed the last block, for the node being
        # built around it. Only the formatter reads it, to keep a comment
        # written above the brace inside the block.
        self.block_end = 0

    def peek(self, k: int = 0) -> Token:
        return self.toks[min(self.pos + k, len(self.toks) - 1)]

    def next(self) -> Token:
        t = self.toks[self.pos]
        self.pos += 1
        return t

    def at_op(self, *ops: str) -> bool:
        t = self.peek()
        return t.kind == "OP" and t.value in ops

    def at_kw(self, *kws: str) -> bool:
        t = self.peek()
        return t.kind == "KW" and t.value in kws

    def at_soft(self, word: str, followed_by: str | None = None) -> bool:
        """A word that acts as a keyword here and is an ordinary name
        anywhere else. `followed_by` is an operator that has to come next
        for the reading to be certain, as the brace does in `before {`."""
        t = self.peek()
        if t.kind != "NAME" or t.value != word:
            return False
        if followed_by is None:
            return True
        after = self.peek(1)
        return after.kind == "OP" and after.value == followed_by

    def at_infix(self, word: str) -> bool:
        """A soft keyword that extends the expression before it. It has to
        sit on the line it extends: otherwise a statement opening with
        `to = 5` would be read as the tail of the expression above it, and
        the misparse points nowhere useful."""
        return (
            self.at_soft(word)
            and self.pos > 0
            and self.peek().line == self.toks[self.pos - 1].line
        )

    def expect_op(self, op: str) -> Token:
        if not self.at_op(op):
            t = self.peek()
            if t.kind == "EOF":
                raise MontyError(f"expected {op!r} before the end of the file", t.line)
            raise MontyError(f"expected {op!r}, found {t.value!r}", t.line)
        return self.next()

    def expect_separator(self, closer: str):
        """Consume the comma between items, or accept the closing token."""
        if self.peek().kind == "EOF":
            raise MontyError("unexpected end of file", self.peek().line)
        if not self.at_op(closer):
            self.expect_op(",")

    def expect_name(self, what: str) -> Token:
        t = self.next()
        if t.kind == "KW":
            raise MontyError(f"expected {what}, and {t.value!r} is a keyword", t.line)
        if t.kind != "NAME":
            raise MontyError(f"expected {what}", t.line)
        return t

    def expect_field(self, what: str) -> Token:
        """A field or member name. Keywords are allowed: a name in this
        position cannot be anything else, and `type` is a real column."""
        t = self.next()
        if t.kind not in ("NAME", "KW"):
            raise MontyError(f"expected {what}", t.line)
        return t

    # program / statements

    def program(self) -> list:
        stmts = []
        while self.peek().kind != "EOF":
            stmts.append(self.statement())
        return stmts

    def block(self) -> list:
        """The statements between braces. The closing brace's line is left
        in self.block_end, for the node the caller is about to build."""
        self.expect_op("{")
        stmts = []
        self.depth += 1
        while not self.at_op("}"):
            if self.peek().kind == "EOF":
                raise MontyError("unterminated block", self.peek().line)
            stmts.append(self.statement())
        self.depth -= 1
        self.block_end = self.next().line
        return stmts

    def statement(self) -> A.Node:
        if self.peek().kind == "DOC":
            doc_t = self.peek()
            parts = []
            while self.peek().kind == "DOC":
                parts.append(self.next().value)
            node = self.bare_statement()
            if not isinstance(node, DOCUMENTED):
                raise MontyError(
                    "a ## doc comment sits on a let, fn or type declaration",
                    doc_t.line,
                    hint="use # for a remark",
                )
            node.doc = "\n".join(parts)
            node.doc_line = doc_t.line
            return node
        return self.bare_statement()

    def bare_statement(self) -> A.Node:
        t = self.peek()
        if t.kind == "KW":
            keyword = STATEMENTS.get(t.value)
            if keyword is not None:
                return keyword(self)
        if self.at_soft("before", "{") or self.at_soft("after", "{"):
            return self.hook_stmt()
        expr = self.expression()
        if self.at_op("=") and isinstance(expr, (A.Name, A.Index, A.Attr)):
            self.next()
            return A.Assign(expr, self.expression(), line=t.line, col=t.col)
        return A.ExprStmt(expr, line=t.line, col=t.col)

    def require_top_level(self, t: Token, what: str):
        if self.depth:
            raise MontyError(f"{what} belongs at the top level of a file", t.line)

    def let_stmt(self) -> A.Node:
        t = self.next()
        if self.at_op("{", "[", "("):
            pattern = self.pattern()
            self.expect_op("=")
            return A.LetPattern(pattern, self.expression(), line=t.line, col=t.col)
        name = self.expect_name("a name after let")
        if self.at_op(","):
            return self.let_pair(name)
        ann = None
        if self.at_op(":"):
            self.next()
            ann = self.type_expr()
        self.expect_op("=")
        return A.Let(name.value, self.expression(), ann=ann, line=name.line, col=name.col)

    def let_pair(self, name: Token) -> A.Node:
        """`let good, issues = ...`, the two-name form. Only a conversion
        produces a second value, so nothing else may be written here."""
        self.next()
        second = self.expect_name("a second name after ','")
        self.expect_op("=")
        value = self.expression()
        if not isinstance(value, A.As) or value.optional:
            raise MontyError(
                "a two-name let takes an 'as' conversion",
                name.line,
                hint="let orders, issues = raw as Order[], or let [a, b] = xs to unpack",
            )
        return A.LetPair(
            name.value, second.value, value,
            second_col=second.col, line=name.line, col=name.col,
        )

    def fn_stmt(self) -> A.Node:
        self.next()
        name = self.expect_name("a function name")
        tyvars, bounds = self.tyvar_list()
        self.expect_op("(")
        params = self.param_list()
        ret_ann = None
        if self.at_op("->"):
            self.next()
            ret_ann = self.type_expr()
        body, arrow = self.fn_body()
        return A.FnDef(
            name.value, params, body, ret_ann=ret_ann, tyvars=tyvars, bounds=bounds,
            arrow=arrow, line=name.line, col=name.col, end=self.block_end,
        )

    def type_stmt(self) -> A.Node:
        self.next()
        name = self.expect_name("a type name")
        tyvars, bounds = self.tyvar_list()
        if bounds:
            raise MontyError(
                "a type alias takes no bound on its parameters", name.line,
                hint="a bound only means something where the body can use it",
            )
        self.expect_op("=")
        return A.TypeDecl(
            name.value, self.type_expr(), tyvars=tyvars, line=name.line, col=name.col
        )

    def hook_stmt(self) -> A.Node:
        t = self.next()
        self.require_top_level(t, repr(t.value))
        body = self.block()
        hook = A.Before if t.value == "before" else A.After
        return hook(body, line=t.line, col=t.col, end=self.block_end)

    def foreign_stmt(self) -> A.Node:
        t = self.next()
        self.require_top_level(t, "a foreign block")
        lib = self.next()
        if lib.kind != "STR":
            raise MontyError(
                "a foreign block names its library plainly, ${} does not belong here", t.line,
                hint='foreign "sqlite3" { ... }',
            )
        self.expect_op("{")
        decls: list = []
        structs: dict = {}  # a struct is in scope for the declarations below it
        while not self.at_op("}"):
            if self.peek().kind == "EOF":
                raise MontyError("unterminated foreign block", t.line)
            decls.append(self.foreign_decl(structs))
        self.next()
        return A.Foreign(lib.value, decls, line=t.line, col=t.col)

    def foreign_decl(self, structs: dict) -> A.Node:
        if self.at_kw("type"):
            raise MontyError("a C struct is declared with 'struct'", self.peek().line)
        if self.at_soft("struct"):
            declared = self.foreign_struct(structs)
            structs[declared.name] = declared
            return declared
        if not self.at_kw("fn"):
            raise MontyError(
                "a foreign block holds struct and fn declarations", self.peek().line
            )
        kw = self.next()
        name = self.expect_name("a C function name")
        self.expect_op("(")
        params = []
        while not self.at_op(")"):
            params.append(self.foreign_param(structs))
            self.expect_separator(")")
        self.next()
        ret = "nil"
        if self.at_op("->"):
            self.next()
            ret = self.foreign_type(structs)
        return A.ForeignFn(name.value, params, ret, line=kw.line, col=name.col)

    def foreign_struct(self, structs: dict) -> A.Node:
        kw = self.next()
        name = self.expect_name("a struct name")
        self.expect_op("{")
        fields = []
        while not self.at_op("}"):
            field = self.expect_field("a field name")
            self.expect_op(":")
            fields.append((field.value, self.foreign_type(structs)))
            self.expect_separator("}")
        self.next()
        return A.ForeignStruct(name.value, fields, line=kw.line, col=name.col)

    def native_stmt(self) -> A.Node:
        t = self.next()
        self.require_top_level(t, "a native declaration")
        if self.at_kw("type"):
            self.next()
            name = self.expect_name("a type name after 'native type'")
            return A.NativeType(name.value, line=name.line, col=name.col)
        if not self.at_kw("fn"):
            raise MontyError(
                "native declares a type or a function", t.line,
                hint="native fn open(path: str) -> Db",
            )
        self.next()
        name = self.expect_name("a function name")
        tyvars, bounds = self.tyvar_list()
        self.expect_op("(")
        params = self.param_list()
        ret_ann = None
        if self.at_op("->"):
            self.next()
            ret_ann = self.type_expr()
        return A.NativeFn(
            name.value, params, ret_ann=ret_ann, tyvars=tyvars, bounds=bounds,
            line=name.line, col=name.col,
        )

    def use_stmt(self) -> A.Node:
        from .modules import default_alias  # modules parses a package with this parser

        t = self.next()
        self.require_top_level(t, "a use")
        spec = self.next()
        if spec.kind != "STR":
            raise MontyError(
                "a use wants a plain path, ${} does not belong here", t.line,
                hint='use "packages/sqlite" as sqlite',
            )
        alias = None
        if self.at_kw("as"):
            self.next()
            alias = self.expect_name("a namespace after 'as'").value
        return A.Use(spec.value, alias or default_alias(spec.value), line=t.line, col=t.col)

    def assert_stmt(self) -> A.Node:
        t = self.next()
        if self.at_soft("fails", "{"):
            self.next()
            body = self.block()
            return A.AssertFails(body, line=t.line, col=t.col, end=self.block_end)
        return A.Assert(self.expression(), line=t.line, col=t.col)

    def for_stmt(self) -> A.Node:
        t = self.next()
        target = self.loop_target("a loop variable")
        if not self.at_kw("in"):
            raise MontyError("expected 'in' in for loop", target.line)
        self.next()
        iterable = self.expression()
        body = self.loop_body()
        return A.For(target, iterable, body, line=target.line, col=t.col, end=self.block_end)

    def loop_target(self, what: str) -> A.Node:
        """What a for loop or a parameterised test binds each round: a
        destructuring pattern, or a name as the one-binding pattern."""
        if self.at_op("{", "[", "("):
            return self.pattern()
        name = self.expect_name(what)
        return A.PBind(name.value, line=name.line, col=name.col)

    def while_stmt(self) -> A.Node:
        t = self.next()
        cond = self.expression()
        body = self.loop_body()
        return A.While(cond, body, line=t.line, col=t.col, end=self.block_end)

    def loop_body(self) -> list:
        self.loops += 1
        body = self.block()
        self.loops -= 1
        return body

    def break_stmt(self) -> A.Node:
        t = self.next()
        if not self.loops:
            raise MontyError("break belongs inside a loop", t.line)
        return A.Break(line=t.line, col=t.col)

    def continue_stmt(self) -> A.Node:
        t = self.next()
        if not self.loops:
            raise MontyError("continue belongs inside a loop", t.line)
        return A.Continue(line=t.line, col=t.col)

    def yield_stmt(self) -> A.Node:
        t = self.next()
        if self.at_end_of_block():
            raise MontyError("yield wants a value", t.line)
        return A.Yield(self.expression(), line=t.line, col=t.col)

    def return_stmt(self) -> A.Node:
        t = self.next()
        value = None if self.at_end_of_block() else self.expression()
        return A.Return(value, line=t.line, col=t.col)

    def at_end_of_block(self) -> bool:
        return self.at_op("}") or self.peek().kind == "EOF"

    def foreign_param(self, structs: dict) -> tuple:
        """A parameter in a foreign declaration: `name: type`, or just a
        type for a signature transcribed straight from a header."""
        if (
            self.peek().kind in ("NAME", "KW")
            and self.peek(1).kind == "OP"
            and self.peek(1).value == ":"
        ):
            label = self.next().value
            self.next()
            return (label, self.foreign_type(structs))
        return ("", self.foreign_type(structs))

    def foreign_type(self, structs: dict):
        """A C type in a foreign declaration: a scalar, a declared struct,
        or a callback written as an ordinary function type."""
        if self.at_kw("fn"):
            self.next()
            self.expect_op("(")
            params = []
            while not self.at_op(")"):
                params.append(self.foreign_param(structs)[1])
                self.expect_separator(")")
            self.next()
            ret = "nil"
            if self.at_op("->"):
                self.next()
                ret = self.foreign_type(structs)
            return Callback(tuple(params), ret)
        named = self.expect_field("a C type")
        if named.value in structs:
            declared = structs[named.value]
            return Struct(declared.name, tuple(declared.fields))
        return named.value

    def test_stmt(self) -> A.Node:
        """test "name" { ... }, optionally parameterized with the same
        `for <pattern> in <expr>` clause an ordinary loop uses."""
        t = self.next()
        self.require_top_level(t, "a test")
        label = self.next()
        if label.kind != "STR":
            raise MontyError(
                "a test wants a plain name, ${} does not belong here", t.line, hint='test "it works" { ... }'
            )
        target, cases = None, None
        if self.at_kw("for"):
            self.next()
            target = self.loop_target("a case variable")
            if not self.at_kw("in"):
                raise MontyError("expected 'in' after a test's case variable", t.line)
            self.next()
            cases = self.expression()
        body = self.block()
        return A.TestDef(
            label.value, body, target=target, cases=cases,
            line=t.line, col=t.col, end=self.block_end,
        )

    def fn_body(self) -> tuple[list, bool]:
        """A block, or `=> expr` sugar for a body of one return."""
        if self.at_op("=>"):
            t = self.next()
            value = self.expression()
            self.block_end = 0  # no brace closes an arrow body
            return [A.Return(value, line=t.line, col=t.col)], True
        return self.block(), False

    def match_expr(self, t) -> A.Node:
        subject = self.expression()
        self.expect_op("{")
        arms = []
        while not self.at_op("}"):
            head = self.peek()
            pattern = self.pattern(refutable=True)
            guard = None
            if self.at_kw("if"):
                self.next()
                guard = self.expression()
            self.expect_op("=>")
            # A brace after => opens a block; a record result needs parens.
            block = self.at_op("{")
            body = self.block() if block else self.expression()
            end = self.block_end if block else 0
            arms.append(A.Arm(pattern, guard, body, line=head.line, col=head.col, end=end))
        self.next()
        if not arms:
            raise MontyError("match wants at least one arm", t.line)
        return A.Match(subject, arms, line=t.line, col=t.col)

    def if_expr(self, t: Token) -> A.Node:
        cond = self.expression()
        then = self.braced_value("if")
        if not self.at_kw("else"):
            raise MontyError(
                "an if used as a value needs an else", self.peek().line,
                hint="let d = if up { 1 } else { -1 }",
            )
        self.next()
        other = self.if_expr(self.next()) if self.at_kw("if") else self.braced_value("else")
        return A.IfExpr(cond, then, other, line=t.line, col=t.col)

    def braced_value(self, what: str) -> A.Node:
        self.expect_op("{")
        if self.at_op("}"):
            raise MontyError(f"the {what} branch of a value needs an expression", self.peek().line)
        value = self.expression()
        self.expect_op("}")
        return value

    def if_stmt(self) -> A.Node:
        t = self.next()  # if
        cond = self.expression()
        then = self.block()
        end = self.block_end
        other = None
        if self.at_kw("else"):
            self.next()
            if self.at_kw("if"):
                nested = self.if_stmt()
                other, end = [nested], nested.end
            else:
                other = self.block()
                end = self.block_end
        return A.If(cond, then, other, line=t.line, col=t.col, end=end)

    def param_list(self) -> list:
        """Parameters after the opening paren: names or destructuring
        patterns, annotations, and trailing defaults."""
        params = []
        seen_default = False
        while not self.at_op(")"):
            if self.at_op("{", "[", "("):
                pat = self.pattern()
                self.expect_op(":")
                ann = self.type_expr()
                params.append(
                    A.Param("", ann, line=pat.line, col=pat.col, pattern=pat)
                )
            else:
                p = self.expect_name("a parameter name")
                ann = None
                if self.at_op(":"):
                    self.next()
                    ann = self.type_expr()
                default = None
                if self.at_op("="):
                    self.next()
                    default = self.expression()
                    seen_default = True
                elif seen_default:
                    raise MontyError(
                        f"parameter {p.value!r} without a default follows one with a default",
                        p.line,
                    )
                params.append(A.Param(p.value, ann, line=p.line, col=p.col, default=default))
            self.expect_separator(")")
        self.next()
        return params

    # patterns, the irrefutable subset of docs/patterns.md

    def pattern(self, refutable: bool = False) -> A.Node:
        first = self.pattern_base(refutable)
        if refutable and self.at_kw("or"):
            options = [first]
            while self.at_kw("or"):
                self.next()
                options.append(self.pattern_base(True))
            return A.POr(options, line=first.line, col=first.col)
        return first

    def pattern_base(self, refutable: bool) -> A.Node:
        t = self.peek()
        if refutable:
            matched = self.match_atom(t)
            if matched is not None:
                return matched
        elif t.kind in ("NUM", "DUR", "STR") or (
            t.kind == "KW" and t.value in ("true", "false", "missing")
        ):
            raise MontyError(
                "a pattern here must bind; literals only match in a match",
                t.line,
                hint="match x { 0 => ... }",
            )
        if t.kind == "NAME":
            self.next()
            return A.PBind(t.value, line=t.line, col=t.col)
        if self.at_op("{"):
            return self.record_pattern(refutable)
        if self.at_op("["):
            return self.list_pattern(refutable)
        if self.at_op("("):
            return self.tuple_pattern(refutable)
        raise MontyError("expected a pattern", t.line)

    def match_atom(self, t: Token) -> A.Node | None:
        """The patterns only a match may write, since none of them binds.
        Returns None for anything else, so the caller carries on."""
        if t.kind == "NAME" and t.value == "_":
            self.next()
            return A.PWild(line=t.line, col=t.col)
        kind = PATTERN_LITERALS.get(t.kind)
        if kind is not None:
            self.next()
            return A.PLit(t.value, kind, line=t.line, col=t.col)
        if t.kind == "OP" and t.value == "-" and self.peek(1).kind in ("NUM", "DUR"):
            self.next()
            number = self.next()
            return A.PLit(-number.value, PATTERN_LITERALS[number.kind], line=t.line, col=t.col)
        if t.kind == "KW":
            if t.value == "missing":
                self.next()
                return A.PMissing(line=t.line, col=t.col)
            if t.value in ("true", "false"):
                self.next()
                return A.PLit(t.value == "true", "bool", line=t.line, col=t.col)
        return None

    def rest_pattern(self, closer: str) -> A.Node:
        dots = self.next()
        name = self.expect_name("a name after '...'")
        if not self.at_op(closer):
            raise MontyError("'...' gathers the rest, so it comes last", dots.line)
        return A.PBind(name.value, line=name.line, col=name.col)

    def record_pattern(self, refutable: bool) -> A.Node:
        t = self.next()
        fields = []
        rest = None
        while not self.at_op("}"):
            if self.at_op("..."):
                rest = self.rest_pattern("}")
                break
            name = self.expect_field("a field name")
            if self.at_op(":"):
                self.next()
                fields.append((name.value, self.pattern(refutable)))
            else:
                fields.append((name.value, A.PBind(name.value, line=name.line, col=name.col)))
            self.expect_separator("}")
        self.expect_op("}")
        if not fields and rest is None:
            raise MontyError("an empty record pattern binds nothing", t.line)
        return A.PRecord(fields, rest, line=t.line, col=t.col)

    def list_pattern(self, refutable: bool) -> A.Node:
        t = self.next()
        items = []
        rest = None
        while not self.at_op("]"):
            if self.at_op("..."):
                rest = self.rest_pattern("]")
                break
            items.append(self.pattern(refutable))
            self.expect_separator("]")
        self.expect_op("]")
        if not items and rest is None and not refutable:
            # Refutably [] is the useful case: it names the empty list.
            raise MontyError("an empty list pattern binds nothing", t.line)
        return A.PList(items, rest, line=t.line, col=t.col)

    def tuple_pattern(self, refutable: bool) -> A.Node:
        t = self.next()
        items = []
        while not self.at_op(")"):
            items.append(self.pattern(refutable))
            self.expect_separator(")")
        self.expect_op(")")
        if len(items) < 2:
            raise MontyError("a tuple pattern wants at least two positions", t.line)
        return A.PTuple(items, line=t.line, col=t.col)

    # types

    def tyvar_list(self) -> tuple:
        """[T, U: ord] after a fn or type name; empty when absent. Gives
        back the names and the bounds written against them."""
        if not self.at_op("["):
            return (), ()
        self.next()
        names, bounds = [], []
        while not self.at_op("]"):
            names.append(self.expect_name("a type parameter name").value)
            if self.at_op(":"):
                self.next()
                bounds.append((names[-1], self.tyvar_bound()))
            self.expect_separator("]")
        self.next()
        if not names:
            raise MontyError("an empty type parameter list", self.peek().line)
        return tuple(names), tuple(bounds)

    def tyvar_bound(self) -> str:
        t = self.expect_name("a bound")
        if t.value not in ("ord", "lit"):
            raise MontyError(
                f"{t.value!r} is not a bound", t.line,
                hint="'ord' means the type has an order, and 'lit' that it is one written-out string",
            )
        return t.value

    def type_expr(self) -> T.Type:
        first = self.type_and()
        if not self.at_kw("or"):
            return first
        members = [first]
        while self.at_kw("or"):
            self.next()
            members.append(self.type_and())
        line = self.peek().line
        for m in members:
            if not isinstance(m, T.LitT):
                raise MontyError(
                    "only literal types can form an 'or' union", line,
                    hint='type Currency = "USD" or "AUD" or "EUR"',
                )
        if len({m.kind for m in members}) != 1:
            raise MontyError("an 'or' union must mix one kind of literal", line)
        return T.UnionT(tuple(members))

    def type_and(self) -> T.Type:
        left = self.type_constrained()
        while self.at_op("&"):
            self.next()
            left = T.AndT(left, self.type_constrained())
        return left

    def type_constrained(self) -> T.Type:
        """A type and the clauses that narrow it: `in [...]` cuts it down to
        a list of values, `where` to the ones a predicate accepts. Both may
        appear, in that order."""
        base = self.type_membership(self.type_postfix())
        return self.type_refinement(base) if self.at_infix("where") else base

    def type_membership(self, base: T.Type) -> T.Type:
        """`num in [1, 2, 3]`, a union of the literals written out."""
        if not self.at_kw("in"):
            return base
        t = self.next()
        if base not in (T.NUM, T.STR, T.BOOL):
            raise MontyError(
                f"a membership type starts from num, str or bool, not {T.pretty_type(base)}",
                t.line,
            )
        self.expect_op("[")
        members = []
        while not self.at_op("]"):
            members.append(self.type_literal())
            self.expect_separator("]")
        self.next()
        if not members:
            raise MontyError("a membership type wants at least one value", t.line)
        want = {T.NUM: "num", T.STR: "str", T.BOOL: "bool"}[base]
        for m in members:
            if m.kind != want:
                raise MontyError(
                    f"{T.pretty_type(m)} is not a {want}, and the base type is {want}",
                    t.line,
                )
        return T.UnionT(tuple(members))

    def type_refinement(self, base: T.Type) -> T.Type:
        """`num where it > 0`, the values a predicate accepts."""
        t = self.next()
        if not (isinstance(base, (T.ListT, T.NamedT)) or base in (T.STR, T.BOOL, T.DUR)
                or T.numeric(base)):
            raise MontyError(
                f"where constrains num, str, bool, dur or a list, not {T.pretty_type(base)}",
                t.line,
            )
        return T.RefinedT(base, self.expression())

    def type_literal(self) -> T.LitT:
        t = self.next()
        if t.kind == "NUM":
            return T.lit(t.value)
        if t.kind == "STR":
            return T.lit(t.value)
        if t.kind == "KW" and t.value in ("true", "false"):
            return T.lit(t.value == "true")
        raise MontyError("a membership type lists literal values", t.line)

    def at_list_suffix(self) -> bool:
        """`[]`, which makes a list of what precedes it, as against `[num]`,
        which passes an argument to a generic alias."""
        return self.at_op("[") and self.peek(1).kind == "OP" and self.peek(1).value == "]"

    def type_postfix(self) -> T.Type:
        base = self.type_base()
        while True:
            if self.at_op("?"):
                self.next()
                base = T.OptT(base)
            elif self.at_list_suffix():
                self.next()
                self.next()
                base = T.ListT(base)
            else:
                return base

    def type_base(self) -> T.Type:
        t = self.peek()
        if t.kind in ("NUM", "STR"):
            self.next()
            return T.lit(t.value)
        if t.kind == "KW" and t.value in ("true", "false"):
            self.next()
            return T.lit(t.value == "true")
        if t.kind == "NAME":
            self.next()
            return self.named_type(t)
        if t.kind == "KW" and t.value == "fn":
            self.next()
            return self.fn_type()
        if self.at_op("{"):
            self.next()
            return self.record_type()
        if self.at_op("("):
            self.next()
            inner = self.type_expr()
            if not self.at_op(","):
                self.expect_op(")")
                return inner
            # The comma marks a tuple here as it does in an expression, so
            # (num) is still a bracketed num.
            parts = [inner]
            while self.at_op(","):
                self.next()
                parts.append(self.type_expr())
            self.expect_op(")")
            return T.TupleT(tuple(parts))
        raise MontyError(f"expected a type, found {t.value!r}", t.line)

    def named_type(self, t: Token) -> T.Type:
        if t.value == "Map" and self.at_op("["):
            self.next()
            key = self.type_expr()
            self.expect_op(",")
            value = self.type_expr()
            self.expect_op("]")
            return T.MapT(key, value)
        if t.value in WRAPPERS and self.at_op("["):
            self.next()
            inner = self.type_expr()
            self.expect_op("]")
            return WRAPPERS[t.value](inner)
        if t.value == "num" and self.at_op("[") and not self.at_list_suffix():
            return self.unit()
        # Only a declared name can be applied or dotted, so a built-in name
        # never has to be told apart from an alias of the same spelling.
        if t.value in TYPE_NAMES:
            return TYPE_NAMES[t.value]
        if self.at_op("[") and not self.at_list_suffix():
            return self.applied_type(t.value, t)
        if self.at_op(".") and self.peek(1).kind == "NAME":
            # A type reached through a module namespace, sqlite.Db. It
            # travels as one dotted name, so every later stage that
            # handles NamedT handles it unchanged.
            self.next()
            name = f"{t.value}.{self.next().value}"
            if self.at_op("[") and not self.at_list_suffix():
                return self.applied_type(name, t)
            return T.NamedT(name, t.line, t.col)
        # The checker resolves it, so a notebook cell can use a type an
        # earlier cell declares.
        return T.NamedT(t.value, t.line, t.col)

    def unit(self) -> T.Type:
        """The brackets of num[m/s^2]. Each / divides by the one name after
        it, and 1 stands where nothing is on top, num[1/s]."""
        self.next()
        factors = []
        sign = 1
        while True:
            t = self.next()
            if t.kind == "NUM" and t.value == 1 and not factors and self.at_op("/"):
                pass
            elif t.kind == "NAME":
                factors.append((t.value, sign * self.unit_power()))
            else:
                raise MontyError(
                    f"expected a unit, found {t.value!r}", t.line, hint="num[m], num[m/s^2], num[1/s]"
                )
            if self.at_op("]"):
                self.next()
                return T.quantity(factors)
            if not (self.at_op("*") or self.at_op("/")):
                raise MontyError(
                    f"expected * or / between units, found {self.peek().value!r}", t.line
                )
            sign = 1 if self.next().value == "*" else -1

    def unit_power(self) -> int:
        if not self.at_op("^"):
            return 1
        self.next()
        t = self.next()
        if t.kind != "NUM" or t.value < 1 or not t.value.is_integer():
            raise MontyError("a unit's power is a whole number of at least 1", t.line)
        return int(t.value)

    def applied_type(self, name: str, t: Token) -> T.Type:
        """Pair[num], a generic alias with its arguments."""
        self.next()
        args = [self.type_expr()]
        while self.at_op(","):
            self.next()
            args.append(self.type_expr())
        self.expect_op("]")
        return T.AppT(name, tuple(args), t.line, t.col)

    def fn_type(self) -> T.Type:
        self.expect_op("(")
        params = []
        while not self.at_op(")"):
            params.append(self.type_expr())
            self.expect_separator(")")
        self.next()
        self.expect_op("->")
        return T.FnT(tuple(params), self.type_expr())

    def record_type(self) -> T.Type:
        fields: dict = {}
        defaults: dict = {}
        while not self.at_op("}"):
            name = self.expect_field("a field name")
            self.expect_op(":")
            fields[name.value] = self.type_expr()
            if self.at_op("="):
                eq = self.next()
                if isinstance(fields[name.value], T.OptT):
                    raise MontyError(
                        f"field {name.value!r} cannot be both optional and defaulted",
                        eq.line,
                        hint="a field with a default is never missing; drop the ?",
                    )
                defaults[name.value] = self.literal_default(name.value)
            self.expect_separator("}")
        self.next()
        return T.record(fields, defaults)

    def literal_default(self, field: str):
        t = self.next()
        negate = False
        if t.kind == "OP" and t.value == "-":
            negate = True
            t = self.next()
        if t.kind == "NUM":
            return -t.value if negate else t.value
        if t.kind == "DUR" and not negate:
            return Duration(t.value)
        if not negate:
            if t.kind == "STR":
                return t.value
            if t.kind == "KW" and t.value in ("true", "false"):
                return t.value == "true"
        raise MontyError(f"the default for {field!r} must be a literal", t.line)

    # expressions, lowest precedence first

    def expression(self) -> A.Node:
        left = self.or_expr()
        while self.at_op("|"):
            t = self.next()
            left = A.Binary("|", left, self.or_expr(), line=t.line, col=t.col)
        return left

    def or_expr(self) -> A.Node:
        left = self.and_expr()
        while self.at_kw("or"):
            t = self.next()
            left = A.Binary("or", left, self.and_expr(), line=t.line, col=t.col)
        return left

    def and_expr(self) -> A.Node:
        left = self.conf_expr()
        while self.at_kw("and"):
            t = self.next()
            left = A.Binary("and", left, self.conf_expr(), line=t.line, col=t.col)
        return left

    def conf_expr(self) -> A.Node:
        left = self.not_expr()
        while self.at_op("@"):
            t = self.next()
            left = A.Binary("@", left, self.not_expr(), line=t.line, col=t.col)
        return left

    def not_expr(self) -> A.Node:
        if self.at_kw("not"):
            t = self.next()
            return A.Unary("not", self.not_expr(), line=t.line, col=t.col)
        return self.comparison()

    def comparison(self) -> A.Node:
        left = self.bit_xor()
        while self.at_op("==", "!=", "<", "<=", ">", ">=") or self.at_kw("in") or self.at_infix("near"):
            t = self.next()
            if t.value == "near":
                right = self.bit_xor()
                within = None
                if self.at_infix("within"):
                    self.next()
                    within = self.bit_xor()
                left = A.Near(left, right, within, line=t.line, col=t.col)
            else:
                left = A.Binary(t.value, left, self.bit_xor(), line=t.line, col=t.col)
        return left

    # Bitwise or is the one that cannot sit here. `|` conditions a
    # distribution and binds looser than everything, so `a | b` reaches the
    # same node from the top of the chain and the checker tells them apart
    # by what the left side is.
    def bit_xor(self) -> A.Node:
        left = self.bit_and()
        while self.at_op("^"):
            t = self.next()
            left = A.Binary("^", left, self.bit_and(), line=t.line, col=t.col)
        return left

    def bit_and(self) -> A.Node:
        left = self.coalesce()
        while self.at_op("&"):
            t = self.next()
            left = A.Binary("&", left, self.coalesce(), line=t.line, col=t.col)
        return left

    def coalesce(self) -> A.Node:
        left = self.similarity()
        if self.at_op("??"):
            t = self.next()
            return A.Binary("??", left, self.coalesce(), line=t.line, col=t.col)
        return left

    def similarity(self) -> A.Node:
        left = self.estimate()
        while self.at_op("~"):
            t = self.next()
            left = A.Binary("~", left, self.estimate(), line=t.line, col=t.col)
        return left

    def estimate(self) -> A.Node:
        left = self.shift()
        if self.at_infix("to"):
            t = self.next()
            left = A.Binary("to", left, self.shift(), line=t.line, col=t.col)
            if self.at_infix("to"):
                raise MontyError("'to' does not chain, write one range", self.peek().line)
        return left

    def shift(self) -> A.Node:
        left = self.additive()
        while self.at_op("<<", ">>"):
            t = self.next()
            left = A.Binary(t.value, left, self.additive(), line=t.line, col=t.col)
        return left

    def additive(self) -> A.Node:
        left = self.multiplicative()
        while self.at_op("+", "-"):
            t = self.next()
            left = A.Binary(t.value, left, self.multiplicative(), line=t.line, col=t.col)
        return left

    def multiplicative(self) -> A.Node:
        left = self.unary()
        while self.at_op("*", "/", "%"):
            t = self.next()
            left = A.Binary(t.value, left, self.unary(), line=t.line, col=t.col)
        return left

    def unary(self) -> A.Node:
        if self.at_op("-", "~"):
            t = self.next()
            return A.Unary(t.value, self.unary(), line=t.line, col=t.col)
        return self.postfix()

    def postfix(self) -> A.Node:
        node = self.primary()
        while True:
            # A call or index must open on the line it extends, so a new
            # line starting with ( or [ is a new statement, not a postfix.
            tok = self.peek()
            if (
                tok.kind == "OP"
                and tok.value in ("(", "[")
                and self.pos > 0
                and tok.line != self.toks[self.pos - 1].line
            ):
                return node
            if self.at_op("("):
                paren = self.peek()
                args, named = self.call_args()
                node = A.Call(node, args, named, line=paren.line, col=paren.col)
            elif self.at_op("."):
                self.next()
                name = self.expect_field("a name after '.'")
                if self.at_op("("):
                    args, named = self.call_args()
                    node = A.Method(node, name.value, args, named, line=name.line, col=name.col)
                else:
                    node = A.Attr(node, name.value, line=name.line, col=name.col)
            elif self.at_op("["):
                node = self.subscript(node, self.next())
            elif self.at_op("|>"):
                self.next()
                node = self.pipe_target(node)
            elif self.at_kw("as"):
                t = self.next()
                optional = False
                if self.at_op("?"):
                    self.next()
                    optional = True
                node = A.As(node, self.type_expr(), optional, line=t.line, col=t.col)
            else:
                return node

    def subscript(self, node, t):
        """One key indexes or slices. Two pick out of an image, and each
        axis is a key of its own."""
        first = self.subscript_key(t)
        if self.at_op(","):
            self.next()
            second = self.subscript_key(t)
            self.expect_op("]")
            return A.Pick(node, first, second, line=t.line, col=t.col)
        self.expect_op("]")
        if isinstance(first, A.Span):
            return A.Slice(node, first.start, first.stop, line=t.line, col=t.col)
        return A.Index(node, first, line=t.line, col=t.col)

    def subscript_key(self, t):
        start = None if self.at_op(":") else self.expression()
        if not self.at_op(":"):
            return start
        self.next()
        stop = None if self.at_op("]", ",") else self.expression()
        return A.Span(start, stop, line=t.line, col=t.col)

    def pipe_target(self, subject: A.Node) -> A.Node:
        """The right side of |>, with the subject as its first argument.

        A pipe is a call written the other way round, so it becomes the
        same node an ordinary call does and only the flag survives. The
        position is the target's, not the arrow's, so an error about the
        function points at the function."""
        t = self.expect_name("a function name after '|>'")
        path = [t]
        while self.at_op(".") and self.peek(1).kind in ("NAME", "KW"):
            self.next()
            path.append(self.next())
        wrote_brackets = self.at_op("(")
        args, named = self.call_args() if wrote_brackets else ([], [])
        args = [subject, *args]
        how = A.Pipe.CALL if wrote_brackets else A.Pipe.BARE
        last = path[-1]
        if len(path) == 1:
            fn = A.Name(t.value, line=t.line, col=t.col)
            return A.Call(fn, args, named, piped=how, line=t.line, col=t.col)
        obj = A.Name(path[0].value, line=path[0].line, col=path[0].col)
        for step in path[1:-1]:
            obj = A.Attr(obj, step.value, line=step.line, col=step.col)
        return A.Method(obj, last.value, args, named, piped=how, line=last.line, col=last.col)

    def call_args(self) -> tuple[list, list]:
        self.expect_op("(")
        args, named = [], []
        while not self.at_op(")"):
            if self.peek().kind == "NAME" and self.peek(1).kind == "OP" and self.peek(1).value == ":":
                name = self.next().value
                self.next()
                named.append((name, self.expression()))
            else:
                if named:
                    raise MontyError("positional argument after a named one", self.peek().line)
                args.append(self.expression())
            self.expect_separator(")")
        self.next()
        return args, named

    def primary(self) -> A.Node:
        t = self.next()
        if t.kind == "EOF":
            raise MontyError("unexpected end of file", t.line)
        if t.kind == "OP" and t.value == "?":
            return A.Hole(line=t.line, col=t.col)
        atom = ATOMS.get(t.kind)
        if atom is not None:
            return atom(t.value, line=t.line, col=t.col)
        if t.kind == "FSTR":
            return self.fstring(t)
        if t.kind == "KW":
            return self.keyword_primary(t)
        opener = OPENERS.get(t.value)
        if opener is not None:
            return opener(self, t)
        raise MontyError(f"unexpected token {t.value!r}", t.line)

    def keyword_primary(self, t: Token) -> A.Node:
        if t.value in ("true", "false"):
            return A.Bool(t.value == "true", line=t.line, col=t.col)
        if t.value == "missing":
            return A.Missing(line=t.line, col=t.col)
        if t.value == "match":
            return self.match_expr(t)
        if t.value == "if":
            return self.if_expr(t)
        if t.value == "fn" and self.at_op("("):
            self.next()
            params = self.param_list()
            ret_ann = None
            if self.at_op("->"):
                self.next()
                ret_ann = self.type_expr()
            body, arrow = self.fn_body()
            return A.FnExpr(
                params, body, ret_ann=ret_ann, arrow=arrow,
                line=t.line, col=t.col, end=self.block_end,
            )
        raise MontyError(f"unexpected keyword {t.value!r}", t.line)

    def fstring(self, t: Token) -> A.Node:
        parts = []
        for part in t.value:
            if part[0] == "text":
                parts.append(("text", A.Str(part[1], line=t.line, col=t.col)))
            else:
                parts.append(("expr", self.interpolation(part)))
        return A.FString(parts, line=t.line, col=t.col)

    def interpolation(self, part: tuple) -> A.Node:
        """One {...} of an f-string, parsed on its own. Its tokens are moved
        onto the line and column the f-string occupies, so an error inside
        one points at the original source and not at the fragment."""
        _, source, line, col = part
        toks = lex(source)
        for tok in toks:
            tok.line, tok.col = line, col + tok.col - 1
        sub = Parser(toks)
        expr = sub.expression()
        if sub.peek().kind != "EOF":
            raise MontyError(
                f"unexpected {sub.peek().value!r} in ${{}} interpolation", line
            )
        return expr

    def group(self, t: Token) -> A.Node:
        expr = self.expression()
        if not self.at_op(","):
            self.expect_op(")")
            return expr
        # A comma is the whole difference between grouping and a tuple, so
        # (x) stays the expression x and there is no one-part tuple.
        items = [expr]
        while self.at_op(","):
            self.next()
            if self.at_op(")"):
                break
            items.append(self.expression())
        self.expect_op(")")
        return A.TupleLit(items, line=t.line, col=t.col)

    def list_literal(self, t: Token) -> A.Node:
        items = []
        while not self.at_op("]"):
            items.append(self.expression())
            self.expect_separator("]")
        self.next()
        return A.ListLit(items, line=t.line, col=t.col)

    def record_literal(self, t: Token) -> A.Node:
        fields = []
        while not self.at_op("}"):
            if self.at_op("..."):
                self.next()
                fields.append((None, self.expression()))
            else:
                name = self.next()
                if name.kind not in ("NAME", "KW", "STR"):
                    raise MontyError("expected a field name", name.line)
                self.expect_op(":")
                fields.append((name.value, self.expression()))
            self.expect_separator("}")
        self.next()
        return A.RecordLit(fields, line=t.line, col=t.col)


# The declarations a ## doc comment may sit on. Everything else takes a
# plain remark instead.
DOCUMENTED = (
    A.Let, A.LetPattern, A.LetPair, A.FnDef, A.TypeDecl, A.NativeFn, A.NativeType,
)

# A keyword that starts a statement can start nothing else, so the first
# token decides which of these runs. Each one consumes its own keyword.
STATEMENTS = {
    "let": Parser.let_stmt,
    "fn": Parser.fn_stmt,
    "type": Parser.type_stmt,
    "foreign": Parser.foreign_stmt,
    "native": Parser.native_stmt,
    "use": Parser.use_stmt,
    "test": Parser.test_stmt,
    "assert": Parser.assert_stmt,
    "if": Parser.if_stmt,
    "for": Parser.for_stmt,
    "while": Parser.while_stmt,
    "break": Parser.break_stmt,
    "continue": Parser.continue_stmt,
    "yield": Parser.yield_stmt,
    "return": Parser.return_stmt,
}

ATOMS = {"NUM": A.Num, "DUR": A.Dur, "STR": A.Str, "NAME": A.Name}

OPENERS = {"(": Parser.group, "[": Parser.list_literal, "{": Parser.record_literal}

PATTERN_LITERALS = {"NUM": "num", "DUR": "dur", "STR": "str"}

WRAPPERS = {"list": T.ListT, "Dist": T.DistT, "Stream": T.StreamT, "Set": T.SetT,
            "Table": T.TableT, "Column": T.ColumnT}


def parse(src: str) -> list:
    return Parser(lex(src)).program()
