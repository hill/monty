import glob as globlib
import json as jsonlib
import math
import operator
from pathlib import Path

from . import ast as A
from . import dist as D
from . import media as M
from . import types as T
from . import validate as V
from .display import Slider, View, render
from .errors import MontyError
from .parser import parse
from .values import (
    MISSING,
    Builtin,
    Closure,
    Duration,
    JsonValue,
    Module,
    Socket,
    Stream,
    pretty,
    pretty_block,
)


class ReturnSignal(Exception):
    def __init__(self, value):
        self.value = value


class BreakSignal(Exception):
    """Leaves the nearest enclosing loop."""


class Env:
    def __init__(self, parent=None):
        self.vars: dict = {}
        self.parent = parent

    def get(self, name: str, line: int):
        env = self
        while env:
            if name in env.vars:
                return env.vars[name]
            env = env.parent
        raise MontyError(f"unknown name {name!r}", line)

    def set(self, name: str, value):
        env = self
        while env:
            if name in env.vars:
                env.vars[name] = value
                return
            env = env.parent
        self.vars[name] = value

    def declare(self, name: str, value):
        self.vars[name] = value


NUM_T = T.NUM
_UNLOADED = object()  # the native half has not been looked for yet

ARITH = {"+": operator.add, "-": operator.sub, "*": operator.mul,
         "/": operator.truediv, "%": operator.mod}
COMPARE = {"==": operator.eq, "!=": operator.ne, "<": operator.lt,
           "<=": operator.le, ">": operator.gt, ">=": operator.ge}


def truthy(v, line: int) -> bool:
    if isinstance(v, bool):
        return v
    if isinstance(v, D.Dist):
        raise MontyError(
            f"branching on a distribution ({v.monty_repr()}) without a confidence level",
            line,
            hint="if p(d) > 0.9 { } or if (d) @ 0.9 { }",
        )
    if isinstance(v, (M.Region, M.Clip)):
        raise MontyError(
            f"branching on perceptual evidence ({v.monty_repr()}) without a confidence level",
            line,
            hint="if r @ 0.8 { }",
        )
    raise MontyError(f"condition must be a bool, found {pretty(v)}", line)


def at_confidence(v, threshold, line: int):
    if not isinstance(threshold, (int, float)):
        raise MontyError("the right side of @ must be a number between 0 and 1", line)
    if isinstance(v, bool):
        return v
    if isinstance(v, (M.Region, M.Clip)):
        return v.conf >= threshold
    if isinstance(v, D.Dist):
        return D.at_confidence(v, threshold)
    if isinstance(v, list):
        return [x for x in v if at_confidence(x, threshold, line)]
    raise MontyError(f"@ wants evidence on its left, found {pretty(v)}", line)


def similarity(a, b, line: int) -> float:
    for left, right in ((a, b), (b, a)):
        if isinstance(left, (M.MImage, M.Transcript, M.MAudio, M.MVideo)) and isinstance(right, str):
            return left.similarity(right)
    if isinstance(a, str) and isinstance(b, str):
        from .providers import base
        from .runtime import runtime

        p = runtime().provider(base.EMBED)
        return M._cosine(p.embed_text(a), p.embed_text(b))
    raise MontyError(f"cannot take ~ of {pretty(a)} and {pretty(b)}", line)


def contains(item, container, line: int):
    if isinstance(container, list):
        return any(monty_eq(item, x) for x in container)
    if isinstance(container, str):
        return str(item) in container
    if isinstance(container, dict):
        return item in container
    if hasattr(container, "contains"):
        if not isinstance(item, str):
            raise MontyError("searching media wants a text query on the left of 'in'", line)
        return container.contains(item)
    raise MontyError(f"'in' cannot search {pretty(container)}", line)


def monty_eq(a, b) -> bool:
    return type(a) is type(b) and a == b if isinstance(a, (bool, str)) else a == b


def binary(op: str, left, right, line: int):
    if op == "@":
        return at_confidence(left, right, line)
    if op == "|":
        return D.given(left, right)
    if op == "~":
        return similarity(left, right, line)
    if op == "in":
        return contains(left, right, line)
    if op == "to":
        return D.estimate(left, right, line)
    lifted = isinstance(left, D.Dist) or isinstance(right, D.Dist)
    if op in ARITH:
        if lifted:
            return D.lift2(ARITH[op], left, right)
        if isinstance(left, Duration) or isinstance(right, Duration):
            return duration_arith(op, left, right, line)
        if isinstance(left, str) and isinstance(right, str) and op == "+":
            return left + right
        if isinstance(left, list) and isinstance(right, list) and op == "+":
            return left + right
        if isinstance(left, (int, float)) and isinstance(right, (int, float)):
            if op in ("/", "%") and right == 0:
                raise MontyError("division by zero", line)
            return float(ARITH[op](left, right))
        raise MontyError(f"cannot {op} {pretty(left)} and {pretty(right)}", line)
    if op in COMPARE:
        if lifted:
            return D.lift2(COMPARE[op], left, right)
        if isinstance(left, Duration) and isinstance(right, Duration):
            return COMPARE[op](left.seconds, right.seconds)
        if op in ("==", "!="):
            eq = monty_eq(left, right)
            return eq if op == "==" else not eq
        try:
            return bool(COMPARE[op](left, right))
        except TypeError:
            raise MontyError(f"cannot compare {pretty(left)} and {pretty(right)}", line)
    raise MontyError(f"unknown operator {op!r}", line)


def match_value(pattern, value):
    """The bindings a refutable pattern takes from a value, or None."""
    match pattern:
        case A.PWild():
            return {}
        case A.PBind(name=name):
            return {name: value}
        case A.PMissing():
            return {} if value is MISSING else None
        case A.PLit(value=lit, kind=kind):
            if value is MISSING:
                return None
            expected = Duration(lit) if kind == "dur" else lit
            return {} if monty_eq(value, expected) else None
        case A.POr(options=options):
            for option in options:
                bound = match_value(option, value)
                if bound is not None:
                    return bound
            return None
        case A.PRecord(fields=fields, rest=rest):
            if not isinstance(value, dict):
                return None
            out = {}
            for fname, sub in fields:
                if fname not in value:
                    return None
                bound = match_value(sub, value[fname])
                if bound is None:
                    return None
                out.update(bound)
            if rest is not None:
                named = {fname for fname, _ in fields}
                out[rest.name] = {k: v for k, v in value.items() if k not in named}
            return out
        case A.PList(items=items, rest=rest):
            if not isinstance(value, list):
                return None
            if rest is None and len(value) != len(items):
                return None
            if rest is not None and len(value) < len(items):
                return None
            out = {}
            for sub, item in zip(items, value):
                bound = match_value(sub, item)
                if bound is None:
                    return None
                out.update(bound)
            if rest is not None:
                out[rest.name] = value[len(items):]
            return out
    return None


def duration_arith(op: str, left, right, line: int):
    ls = left.seconds if isinstance(left, Duration) else left
    rs = right.seconds if isinstance(right, Duration) else right
    both = isinstance(left, Duration) and isinstance(right, Duration)
    if op in ("+", "-") and both:
        return Duration(ARITH[op](ls, rs))
    if op == "*" and not both:
        return Duration(ls * rs)
    if op == "/" and isinstance(left, Duration):
        return ls / rs if both else Duration(ls / rs)
    raise MontyError(f"cannot {op} {pretty(left)} and {pretty(right)}", line)


class Interpreter:
    def __init__(self, path=None, loader=None):
        self.path = path  # this file, so `use` resolves relative to it
        self._loader = loader
        self.globals = Env()
        install_builtins(self.globals)
        self.types: dict[str, T.Type] = {}
        # None means "skip test blocks"; monty test sets it to a list.
        self.collect_tests: list | None = None
        self.hooks: list = []  # (kind, body) for before/after, in source order
        self._natives = _UNLOADED
        from .check import Checker

        self.checker = Checker(path=path, loader=loader)

    @property
    def loader(self):
        if self._loader is None:
            self._loader = self.checker.loader
        return self._loader

    def native(self, kind: str, name: str, line: int):
        """The Python object a native declaration names. Missing pieces are
        an error at load time, so a declaration is never a lie."""
        if self._natives is _UNLOADED:
            from .modules import load_native

            self._natives = (
                None if self.path is None else load_native(Path(self.path))
            )
        if self._natives is None:
            raise MontyError(
                f"native {kind} {name!r} has no implementation", line,
                hint="add a native.py beside this file",
            )
        found = getattr(self._natives, name, None)
        if found is None:
            raise MontyError(
                f"{self._natives.__name__.split('_')[-1]}.py does not define {name!r}",
                line,
            )
        return found

    def run(self, src: str, autouse: bool = False):
        """Check then execute a program. Returns a trailing expression's value.

        autouse is for eval and the REPL only: a bare package name on the
        search path imports itself. A file keeps its imports written down.
        """
        from .errors import MontyCheckError

        before = set(self.checker.module)
        stmts = parse(src)
        if autouse:
            from .modules import autouse as _autouse

            stmts = _autouse(stmts, self.path, known=set(self.globals.vars))
        check = self.checker.check_program(stmts)
        if check.diags:
            raise MontyCheckError(check.diags)
        # Declare top-level names first, so a call may appear above the
        # function it names and a type may name one declared later. Twice,
        # because a declaration can depend on another; the first round is
        # tolerant and the second reports anything still unresolved.
        # Declarations are idempotent, so running them again below is safe.
        from .check import Checker

        for tolerant in (True, False):
            for stmt in stmts:
                if isinstance(stmt, Checker.DECLARATIONS):
                    try:
                        self.exec(stmt, self.globals)
                    except MontyError:
                        if not tolerant:
                            raise
        result = None
        try:
            for stmt in stmts:
                result = self.exec(stmt, self.globals)
        except Exception:
            # A failed entry must not leave the checker believing in
            # names the runtime never bound.
            for name in set(self.checker.module) - before:
                if name not in self.globals.vars:
                    del self.checker.module[name]
            raise
        return result

    def exec(self, stmt, env: Env):
        match stmt:
            case A.Let(name=name, value=value, ann=ann):
                result = self.eval(value, env)
                if ann is not None and isinstance(result, JsonValue):
                    result = self.coerce(result, ann, value, stmt.line)
                env.declare(name, result)
            case A.Assign(target=target, value=value):
                self.assign(target, self.eval(value, env), env)
            case A.FnDef(name=name, params=params, body=body):
                closure = Closure(
                    name, [p.name for p in params], body, env,
                    {p.name: p.default for p in params if p.default is not None},
                    {i: p.pattern for i, p in enumerate(params) if p.pattern is not None},
                )
                closure.is_generator = A.has_yield(body)
                env.declare(name, closure)
            case A.TestDef():
                # `monty run` ignores tests; `monty test` sets collect_tests
                # to a list and runs what lands in it.
                if self.collect_tests is not None:
                    self.collect_tests.append(stmt)
            case A.Foreign(lib=lib, decls=decls):
                from . import ffi

                for decl in decls:
                    if isinstance(decl, A.ForeignStruct):
                        self.types[decl.name] = ffi.monty_param(
                            ffi.Struct(decl.name, tuple(decl.fields))
                        )
                        continue
                    specs = [spec for _, spec in decl.params]
                    labels = [label for label, _ in decl.params]
                    try:
                        env.declare(
                            decl.name,
                            Builtin(
                                decl.name,
                                ffi.bind(
                                    lib, decl.name, specs, decl.ret, self.path, labels
                                ),
                            ),
                        )
                    except MontyError as error:
                        raise MontyError(error.message, decl.line, error.hint) from error
            case A.NativeType(name=name):
                self.types[name] = T.Opaque(name)
                self.native("type", name, stmt.line)
            case A.NativeFn(name=name):
                env.declare(name, Builtin(name, self.native("fn", name, stmt.line)))
            case A.Use(path=spec, alias=alias):
                module = self.loader.load(spec, self.path)
                env.declare(
                    alias,
                    Module(alias, {n: module.env.vars[n] for n in module.values}),
                )
                for name, t in module.types.items():
                    self.types[f"{alias}.{name}"] = t
            case A.Hook(kind=kind, body=body):
                if self.collect_tests is not None:
                    self.hooks.append((kind, body))
            case A.Assert(expr=expr, body=body):
                self.exec_assert(stmt, expr, body, env)
            case A.If(cond=cond, then=then, other=other):
                if truthy(self.eval(cond, env), stmt.line):
                    self.exec_block(then, Env(env))
                elif other is not None:
                    self.exec_block(other, Env(env))
            case A.For(var=var, iterable=iterable, body=body):
                seq = self.eval(iterable, env)
                if isinstance(seq, str):
                    seq = list(seq)
                if not isinstance(seq, (list, Stream)):
                    raise MontyError(f"cannot loop over {pretty(seq)}", stmt.line)
                for item in seq:
                    inner = Env(env)
                    if stmt.pattern is not None:
                        self.destructure(stmt.pattern, item, inner, stmt.line)
                    else:
                        inner.declare(var, item)
                    try:
                        self.exec_block(body, inner)
                    except BreakSignal:
                        break
            case A.LetPattern(pattern=pattern, value=value):
                self.destructure(pattern, self.eval(value, env), env, stmt.line)
            case A.LetPair(first=first, second=second, value=value):
                got, issues = self.eval_pair(value, env)
                env.declare(first, got)
                env.declare(
                    second,
                    [{"path": path or "$", "message": message} for path, message in issues],
                )
            case A.TypeDecl(name=name, type=t, tyvars=tyvars):
                try:
                    if tyvars:
                        body = T.resolve_named(t, self.types, {v: T.TVar(v) for v in tyvars})
                        self.types[name] = T.AliasScheme(tyvars, body)
                    else:
                        self.types[name] = T.resolve_named(t, self.types)
                except ValueError as error:
                    raise MontyError(str(error), stmt.line)
            case A.Break():
                raise BreakSignal()
            case A.While(cond=cond, body=body):
                guard = 0
                while truthy(self.eval(cond, env), stmt.line):
                    try:
                        self.exec_block(body, Env(env))
                    except BreakSignal:
                        break
                    guard += 1
                    if guard > 100_000_000:
                        raise MontyError("this loop does not end", stmt.line)
            case A.Return(value=value):
                raise ReturnSignal(None if value is None else self.eval(value, env))
            case A.ExprStmt(expr=expr):
                return self.eval(expr, env)
        return None

    def exec_block(self, stmts: list, env: Env):
        for stmt in stmts:
            self.exec(stmt, env)

    def exec_assert(self, stmt, expr, body, env: Env):
        if body is not None:
            try:
                self.exec_block(body, Env(env))
            except MontyError:
                return  # the failure is what the assertion wanted
            raise MontyError("this block was expected to fail, and did not", stmt.line)
        if truthy(self.eval(expr, env), stmt.line):
            return
        raise MontyError(self.assert_detail(expr, env), stmt.line)

    def assert_detail(self, expr, env: Env) -> str:
        """A failed assertion shows its own source, and for a comparison the
        two values that did not relate as claimed."""
        from .format import Formatter

        render = Formatter("").expression
        lines = [f"assert {render(expr)}"]
        node = expr
        # `a and b`: report whichever conjunct is the one that failed.
        while isinstance(node, A.Binary) and node.op == "and":
            left = self.eval(node.left, env)
            node = node.left if not truthy(left, node.line) else node.right
        if isinstance(node, A.Unary) and node.op == "not":
            lines.append(f"  {render(node.operand)} is {pretty(self.eval(node.operand, env))}")
        elif (isinstance(node, A.Binary) and node.op in COMPARE) or isinstance(node, A.Near):
            lines.append(f"  left:  {pretty_block(self.eval(node.left, env))}")
            lines.append(f"  right: {pretty_block(self.eval(node.right, env))}")
        elif node is not expr:
            lines.append(f"  {render(node)} is false")
        return "\n".join(lines)

    def exec_gen(self, stmts: list, env: Env):
        """Execute a generator body, suspending at each yield. Only the
        statements that can contain a yield need generator treatment;
        everything else runs through exec."""
        for stmt in stmts:
            match stmt:
                case A.Yield(value=value):
                    yield self.eval(value, env)
                case A.If(cond=cond, then=then, other=other):
                    if truthy(self.eval(cond, env), stmt.line):
                        yield from self.exec_gen(then, Env(env))
                    elif other is not None:
                        yield from self.exec_gen(other, Env(env))
                case A.Break():
                    raise BreakSignal()
                case A.While(cond=cond, body=body):
                    try:
                        while truthy(self.eval(cond, env), stmt.line):
                            yield from self.exec_gen(body, Env(env))
                    except BreakSignal:
                        pass
                case A.For(var=var, iterable=iterable, body=body):
                    seq = self.eval(iterable, env)
                    if isinstance(seq, str):
                        seq = list(seq)
                    if not isinstance(seq, (list, Stream)):
                        raise MontyError(f"cannot loop over {pretty(seq)}", stmt.line)
                    try:
                        for item in seq:
                            inner = Env(env)
                            if stmt.pattern is not None:
                                self.destructure(stmt.pattern, item, inner, stmt.line)
                            else:
                                inner.declare(var, item)
                            yield from self.exec_gen(body, inner)
                    except BreakSignal:
                        pass
                case _:
                    self.exec(stmt, env)

    def assign(self, target, value, env: Env):
        match target:
            case A.Name(ident=ident):
                env.set(ident, value)
            case A.Index(obj=obj, index=index):
                container = self.eval(obj, env)
                key = self.eval(index, env)
                if isinstance(container, list):
                    container[self.list_index(container, key, target.line)] = value
                elif isinstance(container, dict):
                    container[key] = value
                else:
                    raise MontyError(f"cannot assign into {pretty(container)}", target.line)
            case A.Attr(obj=obj, name=name):
                container = self.eval(obj, env)
                if isinstance(container, Module):
                    raise MontyError(
                        f"cannot assign into the module {container.name!r}", target.line
                    )
                if isinstance(container, dict):
                    container[name] = value
                else:
                    raise MontyError(f"cannot assign into {pretty(container)}", target.line)

    def list_index(self, seq, key, line: int) -> int:
        if not isinstance(key, (int, float)) or (isinstance(key, float) and not key.is_integer()):
            raise MontyError("list index must be a whole number", line)
        i = int(key)
        if not -len(seq) <= i < len(seq):
            raise MontyError(f"index {i} out of range for length {len(seq)}", line)
        return i

    def eval(self, node, env: Env):
        match node:
            case A.Num(value=value):
                return value
            case A.Dur(seconds=seconds):
                return Duration(seconds)
            case A.Str(value=value):
                return value
            case A.Bool(value=value):
                return value
            case A.Missing():
                return MISSING
            case A.FString(parts=parts):
                out = []
                for kind, part in parts:
                    if kind == "text":
                        out.append(part.value)
                    else:
                        v = self.eval(part, env)
                        out.append(v if isinstance(v, str) else pretty(v))
                return "".join(out)
            case A.FnExpr(params=params, body=body):
                closure = Closure(
                    "fn", [p.name for p in params], body, env,
                    {p.name: p.default for p in params if p.default is not None},
                    {i: p.pattern for i, p in enumerate(params) if p.pattern is not None},
                )
                closure.is_generator = A.has_yield(body)
                return closure
            case A.Name(ident=ident):
                return env.get(ident, node.line)
            case A.ListLit(items=items):
                return [self.eval(x, env) for x in items]
            case A.RecordLit(fields=fields):
                out = {}
                for name, x in fields:
                    v = self.eval(x, env)
                    if name is None:
                        if not isinstance(v, dict):
                            raise MontyError(
                                f"can only spread a record, got {pretty(v)}", x.line
                            )
                        out.update(v)
                    else:
                        out[name] = v
                return out
            case A.Unary(op=op, operand=operand):
                v = self.eval(operand, env)
                if op == "-":
                    if isinstance(v, D.Dist):
                        return D.lift1(operator.neg, v)
                    if isinstance(v, (int, float)):
                        return -v
                    raise MontyError(f"cannot negate {pretty(v)}", node.line)
                if isinstance(v, D.Dist):
                    return D.lift1(operator.not_, v)
                return not truthy(v, node.line)
            case A.As():
                return self.eval_as(node, env)
            case A.Sift(expr=inner, type=ann):
                good, _ = self.eval_sift(inner, ann, env, node.line)
                return good
            case A.Near(left=left, right=right, within=within):
                lv = self.eval(left, env)
                rv = self.eval(right, env)
                wv = self.eval(within, env) if within is not None else None
                if isinstance(lv, D.Dist) or isinstance(rv, D.Dist):
                    return D.lift2(lambda a, b: _near(a, b, wv), lv, rv)
                return _near(lv, rv, wv)
            case A.Binary(op=op, left=left, right=right):
                if op == "??":
                    lv = self.eval(left, env)
                    return self.eval(right, env) if lv is MISSING else lv
                if op in ("and", "or"):
                    lv = self.eval(left, env)
                    if isinstance(lv, D.Dist):
                        rv = self.eval(right, env)
                        return D.lift2(
                            (lambda x, y: bool(x) and bool(y))
                            if op == "and"
                            else (lambda x, y: bool(x) or bool(y)),
                            lv,
                            rv,
                        )
                    if op == "and":
                        if not truthy(lv, node.line):
                            return False
                        rv = self.eval(right, env)
                        if isinstance(rv, D.Dist):
                            return rv
                        return truthy(rv, node.line)
                    if truthy(lv, node.line):
                        return True
                    rv = self.eval(right, env)
                    if isinstance(rv, D.Dist):
                        return rv
                    return truthy(rv, node.line)
                return binary(op, self.eval(left, env), self.eval(right, env), node.line)
            case A.Call(fn=fn, args=args, named=named):
                return self.call(
                    self.eval(fn, env),
                    [self.eval(a, env) for a in args],
                    {k: self.eval(v, env) for k, v in named},
                    node.line,
                )
            case A.Method(obj=obj, name=name, args=args, named=named):
                target = self.eval(obj, env)
                if name == "ask" and len(args) == 1 and not named:
                    t = self.type_for(args[0], env)
                    if isinstance(t, T.RecordT):
                        return self.method(target, name, [t], {}, node.line)
                argv = [self.eval(a, env) for a in args]
                kwargs = {k: self.eval(v, env) for k, v in named}
                return self.method(target, name, argv, kwargs, node.line)
            case A.Attr(obj=obj, name=name):
                target = self.eval(obj, env)
                if isinstance(target, Module):
                    if name not in target.fields:
                        raise MontyError(
                            f"module {target.name!r} has no {name!r}", node.line
                        )
                    return target.fields[name]
                if isinstance(target, dict):
                    if name not in target:
                        raise MontyError(f"record has no field {name!r}", node.line)
                    return target[name]
                raise MontyError(f"{pretty(target)} has no field {name!r}", node.line)
            case A.Index(obj=obj, index=index):
                container = self.eval(obj, env)
                key = self.eval(index, env)
                if isinstance(container, list):
                    return container[self.list_index(container, key, node.line)]
                if isinstance(container, str):
                    return container[self.list_index(container, key, node.line)]
                if isinstance(container, dict):
                    if key not in container:
                        raise MontyError(f"record has no field {key!r}", node.line)
                    return container[key]
                if isinstance(container, M.MImage):
                    return container.index(key)
                raise MontyError(f"cannot index {pretty(container)}", node.line)
            case A.Match(subject=subject, arms=arms):
                value = self.eval(subject, env)
                for arm in arms:
                    bound = match_value(arm.pattern, value)
                    if bound is None:
                        continue
                    inner = Env(env)
                    for name, item in bound.items():
                        inner.declare(name, item)
                    if arm.guard is not None and not truthy(
                        self.eval(arm.guard, inner), arm.line
                    ):
                        continue
                    if isinstance(arm.body, list):
                        result = None
                        for stmt in arm.body:
                            result = self.exec(stmt, inner)
                        return result
                    return self.eval(arm.body, inner)
                raise MontyError(f"no arm matched {pretty(value)}", node.line)
            case A.Slice(obj=obj, start=start, stop=stop):
                container = self.eval(obj, env)
                s = None if start is None else self.eval(start, env)
                e = None if stop is None else self.eval(stop, env)
                if isinstance(container, (list, str)):
                    si = None if s is None else self.list_index(container, s, node.line)
                    ei = None if e is None else int(e)
                    return container[si:ei]
                if isinstance(container, (M.MAudio, M.MVideo)):
                    return container.slice(s, e)
                raise MontyError(f"cannot slice {pretty(container)}", node.line)
        raise MontyError(f"cannot evaluate {type(node).__name__}", getattr(node, "line", 0))

    def type_for(self, node, env: Env):
        """A Name argument that denotes a type rather than a value."""
        if not isinstance(node, A.Name):
            return None
        try:
            env.get(node.ident, node.line)
            return None
        except MontyError:
            pass
        if node.ident in self.types:
            return self.types[node.ident]
        from .parser import TYPE_NAMES

        return TYPE_NAMES.get(node.ident)

    def resolve_type(self, t, line: int) -> T.Type:
        try:
            return T.resolve_named(t, self.types)
        except ValueError as error:
            raise MontyError(str(error), line)

    def coerce(self, value, ann, expr, line: int, optional: bool = False):
        """The conversion behind `as`, shared with an annotated let, so both
        report the same failure."""
        t = self.resolve_type(ann, line)
        if t == NUM_T and isinstance(value, str):
            # x as num parses a string at the top level only; a string in
            # a number field still fails.
            try:
                return float(value)
            except ValueError:
                pass  # fall through to convert's issue
        converted, issues = V.convert(value, t)
        if not issues:
            return converted
        if optional:
            return MISSING
        from .format import Formatter

        source = Formatter("").expression(expr)
        name = T.pretty_type(ann)
        raise V.conversion_error(value, t, issues, source, name, line)

    def eval_as(self, node: A.As, env: Env):
        value = self.eval(node.expr, env)
        return self.coerce(value, node.type, node.expr, node.line, node.optional)

    def eval_sift(self, expr, t, env: Env, line: int):
        value = self.eval(expr, env)
        resolved = self.resolve_type(t, line)
        elem = resolved.elem if isinstance(resolved, T.ListT) else resolved
        try:
            return V.sift(value, elem)
        except MontyError as error:
            raise MontyError(error.message, line, error.hint)

    def eval_pair(self, node: A.As, env: Env):
        """let value, issues = expr as T. A list type converts row by row
        and keeps the good ones; any other type converts once and yields
        missing when it does not fit."""
        resolved = self.resolve_type(node.type, node.line)
        if isinstance(resolved, T.ListT):
            return self.eval_sift(node.expr, node.type, env, node.line)
        value = self.eval(node.expr, env)
        converted, issues = V.convert(value, resolved)
        return (MISSING if issues else converted), issues

    def destructure(self, pat, value, env: Env, line: int):
        match pat:
            case A.PBind(name=name):
                env.declare(name, value)
            case A.PRecord(fields=fields, rest=rest):
                if not isinstance(value, dict):
                    raise MontyError(f"cannot destructure {pretty(value)} as a record", line)
                taken = set()
                for fname, sub in fields:
                    if fname not in value:
                        raise MontyError(f"record has no field {fname!r}", line)
                    taken.add(fname)
                    self.destructure(sub, value[fname], env, line)
                if rest is not None:
                    env.declare(rest.name, {k: v for k, v in value.items() if k not in taken})
            case A.PList(items=items, rest=rest):
                if not isinstance(value, list):
                    raise MontyError(f"cannot destructure {pretty(value)} as a list", line)
                if rest is None and len(value) != len(items):
                    raise MontyError(
                        f"cannot destructure a list of {len(value)} into {len(items)} names",
                        line,
                    )
                if rest is not None and len(value) < len(items):
                    raise MontyError(
                        f"cannot destructure a list of {len(value)} into at least {len(items)} names",
                        line,
                    )
                for sub, item in zip(items, value):
                    self.destructure(sub, item, env, line)
                if rest is not None:
                    env.declare(rest.name, value[len(items):])

    def call(self, fn, args: list, kwargs: dict, line: int):
        if isinstance(fn, Builtin):
            try:
                if getattr(fn.fn, "wants_interpreter", False):
                    # A native that calls back into monty, which is how a
                    # package wraps a closure in a transaction.
                    return fn.fn(self, line, *args, **kwargs)
                return fn.fn(*args, **kwargs)
            except MontyError:
                raise
            except (TypeError, ValueError) as e:
                raise MontyError(f"{fn.name}: {e}", line)
        if isinstance(fn, Closure):
            total = len(fn.params)
            if len(args) > total:
                raise MontyError(
                    f"{fn.name} wants at most {total} arguments, got {len(args)}", line
                )
            values = dict(enumerate(args))
            for key, value in kwargs.items():
                if key not in fn.params:
                    raise MontyError(f"{fn.name} has no parameter {key!r}", line)
                i = fn.params.index(key)
                if i in values:
                    raise MontyError(f"parameter {key!r} is given twice", line)
                values[i] = value
            defaults = fn.defaults or {}
            env = Env(fn.env)
            for i, p in enumerate(fn.params):
                if i not in values:
                    if p not in defaults:
                        raise MontyError(f"{fn.name} is missing argument {p or i + 1!r}", line)
                    values[i] = self.eval(defaults[p], Env(fn.env))
                pattern = (fn.patterns or {}).get(i)
                if pattern is not None:
                    self.destructure(pattern, values[i], env, line)
                else:
                    env.declare(p, values[i])
            if getattr(fn, "is_generator", False):
                def gen():
                    try:
                        yield from self.exec_gen(fn.body, env)
                    except ReturnSignal:
                        return

                return Stream(f"{fn.name}()", gen())
            try:
                self.exec_block(fn.body, env)
            except ReturnSignal as r:
                return r.value
            return None
        raise MontyError(f"{pretty(fn)} is not callable", line)

    def method(self, target, name: str, args: list, kwargs: dict, line: int):
        if isinstance(target, (Module, dict)):
            fields = target.fields if isinstance(target, Module) else target
            if name in fields:
                return self.call(fields[name], args, kwargs, line)
            what = f"module {target.name!r}" if isinstance(target, Module) else "record"
            raise MontyError(f"{what} has no {name!r}", line)
        handler = getattr(target, "m_" + name, None)
        if handler is not None:
            try:
                return handler(*args, **kwargs)
            except MontyError:
                raise
            except (TypeError, ValueError) as e:
                raise MontyError(f"{name}: {e}", line)
        if isinstance(target, str):
            if name == "lower" and not args:
                return target.lower()
            if name == "upper" and not args:
                return target.upper()
            if name == "trim" and not args:
                return target.strip()
            if name == "lines" and not args:
                return target.splitlines()
            if name == "split" and len(args) == 1:
                sep = args[0]
                if not isinstance(sep, str) or not sep:
                    raise MontyError("split wants a non-empty separator string", line)
                return target.split(sep)
            if name in ("matches", "search") and len(args) == 1:
                import re

                try:
                    found = re.search(str(args[0]), target)
                except re.error as error:
                    raise MontyError(f"bad pattern: {error}", line) from None
                if name == "matches":
                    return found is not None
                return found.group(0) if found is not None else MISSING
            if name == "replace" and len(args) == 2:
                return target.replace(str(args[0]), str(args[1]))
            if name == "trim_start" and not args:
                return target.lstrip()
            if name == "trim_end" and not args:
                return target.rstrip()
            if name in ("starts_with", "ends_with") and len(args) == 1:
                probe = target.startswith if name == "starts_with" else target.endswith
                return probe(str(args[0]))
            if name == "index_of" and len(args) == 1:
                position = target.find(str(args[0]))
                return MISSING if position < 0 else float(position)
            if name == "repeat" and len(args) == 1:
                count = args[0]
                if not isinstance(count, float) or not count.is_integer() or count < 0:
                    raise MontyError(f"repeat wants a whole number of copies, got {pretty(count)}", line)
                return target * int(count)
            if name in ("pad_start", "pad_end") and len(args) in (1, 2):
                width = args[0]
                if not isinstance(width, float) or not width.is_integer() or width < 0:
                    raise MontyError(f"{name} wants a whole width, got {pretty(width)}", line)
                fill = args[1] if len(args) == 2 else " "
                if not isinstance(fill, str) or len(fill) != 1:
                    raise MontyError(f"{name} wants a single fill character, got {pretty(fill)}", line)
                pad = target.rjust if name == "pad_start" else target.ljust
                return pad(int(width), fill)
        if isinstance(target, list):
            if name == "join" and len(args) == 1:
                return args[0].join(target)
            if name == "map" and len(args) == 1:
                return [self.call(args[0], [x], {}, line) for x in target]
            if name == "filter" and len(args) == 1:
                return [x for x in target if truthy(self.call(args[0], [x], {}, line), line)]
            if name == "reduce" and len(args) == 2:
                acc = args[1]
                for x in target:
                    acc = self.call(args[0], [acc, x], {}, line)
                return acc
        raise MontyError(f"{pretty(target)} has no method {name!r}", line)


def _fail(message):
    """Stop the program with a message. A library has to be able to say
    why it failed; monty's error model is that saying so ends the run."""
    raise MontyError(str(message))


def _json_of(value):
    """Monty data as Json, the inverse of `as`. A package that builds rows
    hands them back untyped, for the caller to convert at its own door."""
    from .values import Duration

    def plain(v):
        if v is MISSING:
            return None
        if isinstance(v, JsonValue):
            return v.data
        if isinstance(v, Duration):
            return v.seconds
        if isinstance(v, dict):
            return {k: plain(x) for k, x in v.items()}
        if isinstance(v, list):
            return [plain(x) for x in v]
        if isinstance(v, (bool, int, float, str)):
            return v
        raise MontyError(f"cannot turn {pretty(v)} into Json")

    return JsonValue(plain(value))


def _json_object(names, values):
    """Untyped data with names decided at run time. A record's fields are
    part of its type, so a program that learns its field names from a file
    or a database cannot build one; this builds Json instead."""
    if len(names) != len(values):
        raise MontyError(
            f"json_object wants as many values as names, got {len(names)} and {len(values)}"
        )
    return _json_of(dict(zip(names, values)))


def _json_names(value):
    """The field names of a Json object. `as` is the door for data whose
    shape a program knows; this is for data whose shape it must discover,
    which is what a driver does."""
    data = value.data if isinstance(value, JsonValue) else value
    if not isinstance(data, dict):
        raise MontyError(f"json_names wants a Json object, got {pretty(value)}")
    return list(data)


def _json_at(value, name):
    data = value.data if isinstance(value, JsonValue) else value
    if not isinstance(data, dict):
        raise MontyError(f"json_at wants a Json object, got {pretty(value)}")
    if name not in data:
        return MISSING
    return JsonValue(data[name])


def _read_text(path) -> str:
    p = Path(str(path)).expanduser()
    if not p.exists():
        raise MontyError(f"no such file: {path}")
    return p.read_text()


def _parse_json(text: str, path):
    try:
        return jsonlib.loads(text)
    except jsonlib.JSONDecodeError as error:
        where = f"{path} " if path else ""
        raise MontyError(f"{where}is not valid JSON: {error}")


def _connect(host, port, timeout=None, tls=False):
    import socket as socketlib

    seconds = timeout.seconds if isinstance(timeout, Duration) else 10.0
    address = f"{host}:{int(port)}"
    try:
        raw = socketlib.create_connection((str(host), int(port)), timeout=seconds)
    except OSError as error:
        raise MontyError(f"could not connect to {address}: {error}") from None
    if tls:
        import ssl

        try:
            raw = ssl.create_default_context().wrap_socket(raw, server_hostname=str(host))
        except (OSError, ssl.SSLError) as error:
            raise MontyError(f"could not secure the connection to {address}: {error}") from None
    # The timeout stays on the socket, so byte reads fail loudly rather
    # than hang. lines() manages its own idle deadline per recv.
    return Socket(raw, address)


def _serve(port):
    import socket as socketlib

    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    try:
        # Loopback only, like every other server monty starts.
        server.bind(("127.0.0.1", int(port)))
        server.listen()
    except OSError as error:
        raise MontyError(f"could not serve on port {int(port)}: {error}") from None

    def gen():
        try:
            while True:
                conn, addr = server.accept()
                yield Socket(conn, f"{addr[0]}:{addr[1]}")
        finally:
            server.close()

    return Stream(f"serve {int(port)}", gen())


def _ord(ch):
    if not isinstance(ch, str) or len(ch) != 1:
        raise MontyError(f"ord wants a single character, got {pretty(ch)}")
    return float(ord(ch))


def _chr(code):
    n = int(code)
    if n < 0 or n > 0x10FFFF or 0xD800 <= n <= 0xDFFF:
        raise MontyError(f"chr has no character for {n}")
    return chr(n)


def _round(value, places=None):
    if places is not None:
        digits = places
        if not isinstance(digits, float) or not digits.is_integer():
            raise MontyError(f"round wants a whole number of places, got {pretty(places)}")
        if isinstance(value, D.Dist):
            return D.lift1(lambda v: round(v, int(digits)), value)
        return float(round(value, int(digits)))
    if isinstance(value, D.Dist):
        return D.lift1(round, value)
    return float(round(value))


def _near(a, b, within=None):
    if isinstance(a, Duration) != isinstance(b, Duration):
        raise MontyError(f"near cannot compare {pretty(a)} and {pretty(b)}")
    x = a.seconds if isinstance(a, Duration) else a
    y = b.seconds if isinstance(b, Duration) else b
    tolerance = within.seconds if isinstance(within, Duration) else within
    if tolerance is None:
        # One part in a million, with an absolute floor so comparisons
        # against zero do not demand exactness.
        tolerance = max(1e-6 * max(abs(x), abs(y)), 1e-12)
    return abs(x - y) <= tolerance


def _json_str(value):
    import json as jsonlib

    def plain(v):
        # A whole number leaves as an integer, matching how monty
        # presents it everywhere else.
        if isinstance(v, float) and v.is_integer():
            return int(v)
        if isinstance(v, dict):
            return {k: plain(x) for k, x in v.items()}
        if isinstance(v, list):
            return [plain(x) for x in v]
        return v

    data = value.data if isinstance(value, JsonValue) else value
    return jsonlib.dumps(plain(data), ensure_ascii=False)


def _stdin_stream():
    import sys

    def gen():
        for line in sys.stdin:
            yield line.rstrip("\r\n")

    return Stream("stdin", gen())


def _tail(path):
    import time

    p = Path(str(path)).expanduser()
    if not p.exists():
        raise MontyError(f"no such file: {path}")

    def gen():
        with open(p) as f:
            f.seek(0, 2)  # follow from the current end; history is read(path).lines()
            buf = ""
            while True:
                chunk = f.readline()
                if chunk:
                    buf += chunk
                    if buf.endswith("\n"):
                        yield buf.rstrip("\r\n")
                        buf = ""
                else:
                    time.sleep(0.2)

    return Stream(f"tail {p.name}", gen())


def _watch(pattern):
    import time

    def gen():
        seen = set()
        while True:
            for path in sorted(globlib.glob(str(pattern))):
                if path not in seen:
                    seen.add(path)
                    yield path
            time.sleep(0.5)

    return Stream(f"watch {pattern}", gen())


def install_builtins(env: Env):
    def reg(name, fn):
        env.declare(name, Builtin(name, fn))

    def as_display(v) -> str:
        return v if isinstance(v, str) else pretty_block(v)

    reg("print", lambda *a: print(" ".join(as_display(v) for v in a)))
    reg("len", lambda v: float(len(v)))
    reg("fields", lambda r: list(r.keys()))
    reg("fail", _fail)
    reg("json_of", _json_of)
    reg("json_object", _json_object)
    reg("json_names", _json_names)
    reg("json_at", _json_at)
    from . import ffi

    reg("cell", ffi.cell)
    reg("cell_ptr", ffi.cell_ptr)
    reg("cell_str", ffi.cell_str)
    reg("ptr_of", ffi.ptr_of)
    reg("null", ffi.null)
    reg("is_null", ffi.is_null)
    reg("range", lambda a, b=None: [float(i) for i in (range(int(a)) if b is None else range(int(a), int(b)))])
    reg("files", lambda pattern: sorted(globlib.glob(str(pattern))))
    reg("read", _read_text)
    reg("connect", _connect)
    reg("serve", _serve)
    reg("stdin", _stdin_stream)
    reg("tail", _tail)
    reg("watch", _watch)
    reg("json", lambda path: JsonValue(_parse_json(_read_text(path), path)))
    reg("json_text", lambda text: JsonValue(_parse_json(text, None)))
    reg("image", M.MImage)
    reg("audio", M.MAudio)
    reg("video", M.MVideo)
    reg("gauss", D.gauss)
    reg("uniform", D.uniform)
    reg("bernoulli", D.bernoulli)
    reg("choice", D.choice)
    reg("sample", D.sample)
    reg("mean", D.mean)
    reg("sd", D.sd)
    reg("p", D.prob)
    reg("prob", D.prob)
    reg("given", D.given)
    reg("observe", D.observe)
    reg("ess", D.ess)
    reg("hist", lambda d: View("histogram", d))
    reg("boxplot", lambda d: View("boxplot", d))
    reg("density", lambda d: View("density", d))
    reg("slider", Slider)
    reg("seed", lambda n: D.set_seed(int(n)))
    reg("sum", lambda xs: float(sum(xs)))
    reg("min", lambda *a: min(a[0]) if len(a) == 1 and isinstance(a[0], list) else min(a))
    reg("max", lambda *a: max(a[0]) if len(a) == 1 and isinstance(a[0], list) else max(a))
    reg("abs", lambda v: D.lift1(abs, v) if isinstance(v, D.Dist) else abs(v))
    reg("round", _round)
    reg("floor", lambda v: D.lift1(math.floor, v) if isinstance(v, D.Dist) else float(math.floor(v)))
    reg("str", lambda v: v if isinstance(v, str) else pretty(v))
    reg("num", lambda v: float(v))
    reg("ord", _ord)
    reg("chr", _chr)
    reg("json_str", _json_str)


def run_file(path: str):
    from pathlib import Path

    with open(path) as f:
        result = Interpreter(path=Path(path)).run(f.read())
    if result is not None:
        print(render(result).text)
    return result
