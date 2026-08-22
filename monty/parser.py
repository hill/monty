from . import ast as A
from . import types as T
from .errors import MontyError
from .lexer import Token, lex

TYPE_NAMES = {
    "num": T.NUM, "str": T.STR, "bool": T.BOOL, "dur": T.DUR, "nil": T.NIL,
    "View": T.VIEW,
    "Image": T.IMAGE, "Region": T.REGION, "Audio": T.AUDIO,
    "Transcript": T.TRANSCRIPT, "Video": T.VIDEO, "Clip": T.CLIP,
}


class Parser:
    def __init__(self, toks: list[Token]):
        self.toks = toks
        self.pos = 0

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

    def expect_op(self, op: str) -> Token:
        if not self.at_op(op):
            t = self.peek()
            if t.kind == "EOF":
                raise MontyError(f"expected {op!r} before the end of the file", t.line)
            raise MontyError(f"expected {op!r}, found {t.value!r}", t.line)
        return self.next()

    def expect_name(self, what: str) -> Token:
        t = self.next()
        if t.kind != "NAME":
            raise MontyError(f"expected {what}", t.line)
        return t

    # program / statements

    def program(self) -> list:
        stmts = []
        while self.peek().kind != "EOF":
            stmts.append(self.statement())
        return stmts

    def block(self) -> list:
        self.expect_op("{")
        stmts = []
        while not self.at_op("}"):
            if self.peek().kind == "EOF":
                raise MontyError("unterminated block", self.peek().line)
            stmts.append(self.statement())
        self.next()
        return stmts

    def statement(self) -> A.Node:
        t = self.peek()
        if self.at_kw("let"):
            self.next()
            name = self.expect_name("a name after let")
            ann = None
            if self.at_op(":"):
                self.next()
                ann = self.type_expr()
            self.expect_op("=")
            return A.Let(name.value, self.expression(), ann=ann, line=name.line, col=name.col)
        if self.at_kw("fn"):
            self.next()
            name = self.expect_name("a function name")
            self.expect_op("(")
            params = []
            while not self.at_op(")"):
                p = self.expect_name("a parameter name")
                ann = None
                if self.at_op(":"):
                    self.next()
                    ann = self.type_expr()
                params.append(A.Param(p.value, ann, line=p.line, col=p.col))
                if self.at_op(","):
                    self.next()
            self.next()
            ret_ann = None
            if self.at_op("->"):
                self.next()
                ret_ann = self.type_expr()
            return A.FnDef(
                name.value, params, self.block(), ret_ann=ret_ann,
                line=name.line, col=name.col,
            )
        if self.at_kw("if"):
            return self.if_stmt()
        if self.at_kw("for"):
            self.next()
            var = self.expect_name("a loop variable")
            if not self.at_kw("in"):
                raise MontyError("expected 'in' in for loop", var.line)
            self.next()
            iterable = self.expression()
            return A.For(
                var.value, iterable, self.block(),
                var_col=var.col, line=var.line, col=t.col,
            )
        if self.at_kw("return"):
            self.next()
            if self.at_op("}") or self.peek().kind == "EOF":
                return A.Return(None, line=t.line, col=t.col)
            return A.Return(self.expression(), line=t.line, col=t.col)
        expr = self.expression()
        if self.at_op("=") and isinstance(expr, (A.Name, A.Index, A.Attr)):
            self.next()
            return A.Assign(expr, self.expression(), line=t.line, col=t.col)
        return A.ExprStmt(expr, line=t.line, col=t.col)

    def if_stmt(self) -> A.Node:
        t = self.next()  # if
        cond = self.expression()
        then = self.block()
        other = None
        if self.at_kw("else"):
            self.next()
            other = [self.if_stmt()] if self.at_kw("if") else self.block()
        return A.If(cond, then, other, line=t.line, col=t.col)

    # types

    def type_expr(self) -> T.Type:
        base = self.type_base()
        while self.at_op("?"):
            self.next()
            base = T.OptT(base)
        return base

    def type_base(self) -> T.Type:
        t = self.peek()
        if t.kind == "NAME":
            self.next()
            if t.value in ("list", "Dist") and self.at_op("["):
                self.next()
                inner = self.type_expr()
                self.expect_op("]")
                return T.ListT(inner) if t.value == "list" else T.DistT(inner)
            if t.value in TYPE_NAMES:
                return TYPE_NAMES[t.value]
            raise MontyError(f"unknown type {t.value!r}", t.line)
        if t.kind == "KW" and t.value == "fn":
            self.next()
            self.expect_op("(")
            params = []
            while not self.at_op(")"):
                params.append(self.type_expr())
                if self.at_op(","):
                    self.next()
            self.next()
            self.expect_op("->")
            return T.FnT(tuple(params), self.type_expr())
        if t.kind == "OP" and t.value == "{":
            self.next()
            fields = {}
            while not self.at_op("}"):
                name = self.expect_name("a field name")
                self.expect_op(":")
                fields[name.value] = self.type_expr()
                if self.at_op(","):
                    self.next()
            self.next()
            return T.record(fields)
        if t.kind == "OP" and t.value == "(":
            self.next()
            inner = self.type_expr()
            self.expect_op(")")
            return inner
        raise MontyError(f"expected a type, found {t.value!r}", t.line)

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
        left = self.similarity()
        while self.at_op("==", "!=", "<", "<=", ">", ">=") or self.at_kw("in"):
            t = self.next()
            left = A.Binary(t.value, left, self.similarity(), line=t.line, col=t.col)
        return left

    def similarity(self) -> A.Node:
        left = self.additive()
        while self.at_op("~"):
            t = self.next()
            left = A.Binary("~", left, self.additive(), line=t.line, col=t.col)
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
        if self.at_op("-"):
            t = self.next()
            return A.Unary("-", self.unary(), line=t.line, col=t.col)
        return self.postfix()

    def postfix(self) -> A.Node:
        node = self.primary()
        while True:
            if self.at_op("("):
                paren = self.peek()
                args, named = self.call_args()
                node = A.Call(node, args, named, line=paren.line, col=paren.col)
            elif self.at_op("."):
                self.next()
                name = self.expect_name("a name after '.'")
                if self.at_op("("):
                    args, named = self.call_args()
                    node = A.Method(node, name.value, args, named, line=name.line, col=name.col)
                else:
                    node = A.Attr(node, name.value, line=name.line, col=name.col)
            elif self.at_op("["):
                t = self.next()
                start = None if self.at_op(":") else self.expression()
                if self.at_op(":"):
                    self.next()
                    stop = None if self.at_op("]") else self.expression()
                    node = A.Slice(node, start, stop, line=t.line, col=t.col)
                else:
                    node = A.Index(node, start, line=t.line, col=t.col)
                self.expect_op("]")
            else:
                return node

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
            if self.at_op(","):
                self.next()
        self.next()
        return args, named

    def primary(self) -> A.Node:
        t = self.next()
        if t.kind == "EOF":
            raise MontyError("unexpected end of file", t.line)
        if t.kind == "NUM":
            return A.Num(t.value, line=t.line, col=t.col)
        if t.kind == "DUR":
            return A.Dur(t.value, line=t.line, col=t.col)
        if t.kind == "STR":
            return A.Str(t.value, line=t.line, col=t.col)
        if t.kind == "NAME":
            return A.Name(t.value, line=t.line, col=t.col)
        if t.kind == "KW":
            if t.value in ("true", "false"):
                return A.Bool(t.value == "true", line=t.line, col=t.col)
            if t.value == "missing":
                return A.Missing(line=t.line, col=t.col)
            raise MontyError(f"unexpected keyword {t.value!r}", t.line)
        if t.kind == "OP" and t.value == "(":
            expr = self.expression()
            self.expect_op(")")
            return expr
        if t.kind == "OP" and t.value == "[":
            items = []
            while not self.at_op("]"):
                items.append(self.expression())
                if self.at_op(","):
                    self.next()
            self.next()
            return A.ListLit(items, line=t.line, col=t.col)
        if t.kind == "OP" and t.value == "{":
            fields = []
            while not self.at_op("}"):
                name = self.next()
                if name.kind not in ("NAME", "STR"):
                    raise MontyError("expected a field name", name.line)
                self.expect_op(":")
                fields.append((name.value, self.expression()))
                if self.at_op(","):
                    self.next()
            self.next()
            return A.RecordLit(fields, line=t.line, col=t.col)
        raise MontyError(f"unexpected token {t.value!r}", t.line)


def parse(src: str) -> list:
    return Parser(lex(src)).program()
