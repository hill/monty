import glob as globlib
import math
import operator

from . import ast as A
from . import dist as D
from . import media as M
from .display import Slider, View, render
from .errors import MontyError
from .parser import parse
from .values import MISSING, Builtin, Closure, Duration, pretty


class ReturnSignal(Exception):
    def __init__(self, value):
        self.value = value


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
    def __init__(self):
        self.globals = Env()
        install_builtins(self.globals)
        from .check import Checker

        self.checker = Checker()

    def run(self, src: str):
        """Check then execute a program. Returns a trailing expression's value."""
        from .errors import MontyCheckError

        stmts = parse(src)
        check = self.checker.check_program(stmts)
        if check.diags:
            raise MontyCheckError(check.diags)
        result = None
        for stmt in stmts:
            result = self.exec(stmt, self.globals)
        return result

    def exec(self, stmt, env: Env):
        match stmt:
            case A.Let(name=name, value=value):
                env.declare(name, self.eval(value, env))
            case A.Assign(target=target, value=value):
                self.assign(target, self.eval(value, env), env)
            case A.FnDef(name=name, params=params, body=body):
                env.declare(name, Closure(name, [p.name for p in params], body, env))
            case A.If(cond=cond, then=then, other=other):
                if truthy(self.eval(cond, env), stmt.line):
                    self.exec_block(then, Env(env))
                elif other is not None:
                    self.exec_block(other, Env(env))
            case A.For(var=var, iterable=iterable, body=body):
                seq = self.eval(iterable, env)
                if isinstance(seq, str):
                    seq = list(seq)
                if not isinstance(seq, list):
                    raise MontyError(f"cannot loop over {pretty(seq)}", stmt.line)
                for item in seq:
                    inner = Env(env)
                    inner.declare(var, item)
                    self.exec_block(body, inner)
            case A.Return(value=value):
                raise ReturnSignal(None if value is None else self.eval(value, env))
            case A.ExprStmt(expr=expr):
                return self.eval(expr, env)
        return None

    def exec_block(self, stmts: list, env: Env):
        for stmt in stmts:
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
            case A.Name(ident=ident):
                return env.get(ident, node.line)
            case A.ListLit(items=items):
                return [self.eval(x, env) for x in items]
            case A.RecordLit(fields=fields):
                return {name: self.eval(x, env) for name, x in fields}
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
            case A.Binary(op=op, left=left, right=right):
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
                argv = [self.eval(a, env) for a in args]
                kwargs = {k: self.eval(v, env) for k, v in named}
                return self.method(target, name, argv, kwargs, node.line)
            case A.Attr(obj=obj, name=name):
                target = self.eval(obj, env)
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

    def call(self, fn, args: list, kwargs: dict, line: int):
        if isinstance(fn, Builtin):
            try:
                return fn.fn(*args, **kwargs)
            except MontyError:
                raise
            except (TypeError, ValueError) as e:
                raise MontyError(f"{fn.name}: {e}", line)
        if isinstance(fn, Closure):
            if kwargs:
                raise MontyError(f"{fn.name} does not take named arguments", line)
            if len(args) != len(fn.params):
                raise MontyError(
                    f"{fn.name} wants {len(fn.params)} arguments, got {len(args)}", line
                )
            env = Env(fn.env)
            for p, a in zip(fn.params, args):
                env.declare(p, a)
            try:
                self.exec_block(fn.body, env)
            except ReturnSignal as r:
                return r.value
            return None
        raise MontyError(f"{pretty(fn)} is not callable", line)

    def method(self, target, name: str, args: list, kwargs: dict, line: int):
        handler = getattr(target, "m_" + name, None)
        if handler is not None:
            try:
                return handler(*args, **kwargs)
            except MontyError:
                raise
            except (TypeError, ValueError) as e:
                raise MontyError(f"{name}: {e}", line)
        if isinstance(target, list):
            if name == "map" and len(args) == 1:
                return [self.call(args[0], [x], {}, line) for x in target]
            if name == "filter" and len(args) == 1:
                return [x for x in target if truthy(self.call(args[0], [x], {}, line), line)]
        raise MontyError(f"{pretty(target)} has no method {name!r}", line)


def install_builtins(env: Env):
    def reg(name, fn):
        env.declare(name, Builtin(name, fn))

    def as_display(v) -> str:
        return v if isinstance(v, str) else pretty(v)

    reg("print", lambda *a: print(" ".join(as_display(v) for v in a)))
    reg("len", lambda v: float(len(v)))
    reg("range", lambda a, b=None: [float(i) for i in (range(int(a)) if b is None else range(int(a), int(b)))])
    reg("files", lambda pattern: sorted(globlib.glob(str(pattern))))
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
    reg("round", lambda v: D.lift1(round, v) if isinstance(v, D.Dist) else float(round(v)))
    reg("floor", lambda v: D.lift1(math.floor, v) if isinstance(v, D.Dist) else float(math.floor(v)))
    reg("str", lambda v: v if isinstance(v, str) else pretty(v))
    reg("num", lambda v: float(v))


def run_file(path: str):
    with open(path) as f:
        result = Interpreter().run(f.read())
    if result is not None:
        print(render(result).text)
    return result
