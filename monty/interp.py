import glob as globlib
import itertools
import json as jsonlib
import math
import operator
import re
import socket as socketlib
import sys
import time
from array import array
from pathlib import Path

from . import ast as A
from . import dist as D
from . import ffi
from . import media as M
from . import types as T
from . import validate as V
from .check import Checker
from .display import Slider, View, render
from .errors import MontyCheckError, MontyError
from .format import Formatter
from .parser import TYPE_NAMES, parse
from .providers import base as providers
from .runtime import runtime
from .signatures import SIGNATURES
from .table import (
    COLUMN_BODIES,
    TABLE_BODIES,
    Column,
    Table,
    gather,
    lift,
    make_column,
    make_table,
    packed,
    spots,
)
from .values import (
    MISSING,
    Builtin,
    Closure,
    Duration,
    JsonValue,
    MontyMap,
    MontySet,
    Namespace,
    Socket,
    Stream,
    pretty,
    pretty_block,
    seconds,
)


class ReturnSignal(Exception):
    def __init__(self, value):
        self.value = value


class BreakSignal(Exception):
    """Leaves the nearest enclosing loop."""


class ContinueSignal(Exception):
    """Ends this round of the nearest enclosing loop."""


class Env:
    def __init__(self, parent=None):
        self.vars: dict = {}
        self.parent = parent
        self.types: dict | None = None  # set on a file's outermost scope

    def declared_types(self) -> dict:
        """The types of the file this scope was written in, which for a
        package's function is not the file that called it."""
        env = self
        while env.types is None:
            env = env.parent
        return env.types

    def find(self, name: str):
        """The value bound to a name, or _UNBOUND. nil is a value in its
        own right, so a None return could not tell it from no binding."""
        env = self
        while env:
            if name in env.vars:
                return env.vars[name]
            env = env.parent
        return _UNBOUND

    def get(self, name: str, line: int):
        value = self.find(name)
        if value is _UNBOUND:
            raise MontyError(f"unknown name {name!r}", line)
        return value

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


_UNLOADED = object()  # the native half has not been looked for yet
_UNBOUND = object()  # no binding, as against a binding whose value is nil

# A while loop that never ends is a mistake, not a program. The limit
# sits far above any real loop and exists only so the mistake is
# reported instead of hanging the terminal.
LOOP_LIMIT = 100_000_000

ARITH = {"+": operator.add, "-": operator.sub, "*": operator.mul,
         "/": operator.truediv, "%": operator.mod}
COMPARE = {"==": operator.eq, "!=": operator.ne, "<": operator.lt,
           "<=": operator.le, ">": operator.gt, ">=": operator.ge}
BITWISE = {"&": operator.and_, "|": operator.or_, "^": operator.xor,
           "<<": operator.lshift, ">>": operator.rshift}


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
    if (
        not isinstance(threshold, (int, float))
        or isinstance(threshold, bool)
        or not 0.0 <= threshold <= 1.0
    ):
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
        p = runtime().provider(providers.EMBED)
        return M.cosine(p.embed_text(a), p.embed_text(b))
    raise MontyError(f"cannot take ~ of {pretty(a)} and {pretty(b)}", line)


def contains(item, container, line: int):
    if isinstance(container, (list, Column)):
        return any(monty_eq(item, x) for x in container)
    if isinstance(container, str):
        return str(item) in container
    if isinstance(container, (dict, MontyMap, MontySet)):
        return item in container
    if hasattr(container, "contains"):
        if not isinstance(item, str):
            raise MontyError("searching media wants a text query on the left of 'in'", line)
        return container.contains(item)
    raise MontyError(f"'in' cannot search {pretty(container)}", line)


def monty_eq(a, b) -> bool:
    # Python counts true as 1, and monty does not. Both sides carry the test,
    # so equality cannot depend on which way round it is written.
    if isinstance(a, tuple) and isinstance(b, tuple):
        return len(a) == len(b) and all(monty_eq(x, y) for x, y in zip(a, b))
    if isinstance(a, (bool, str)) or isinstance(b, (bool, str)):
        return type(a) is type(b) and a == b
    return a == b


def lifted(left, right) -> bool:
    """Whether either side is a distribution, in which case the operator
    applies inside both and the result is a distribution too."""
    return isinstance(left, D.Dist) or isinstance(right, D.Dist)


def numeric_arith(op: str, left, right, line: int):
    if op in ("/", "%") and right == 0:
        raise MontyError("division by zero", line)
    return float(ARITH[op](left, right))


def arith(op: str, left, right, line: int):
    if lifted(left, right):
        return D.lift2(ARITH[op], left, right)
    if isinstance(left, Duration) or isinstance(right, Duration):
        return duration_arith(op, left, right, line)
    if isinstance(left, (int, float)) and isinstance(right, (int, float)):
        return numeric_arith(op, left, right, line)
    # Two strings or two lists join. A string and a list do not.
    if op == "+" and type(left) is type(right) and isinstance(left, (str, list)):
        return left + right
    raise MontyError(f"cannot {op} {pretty(left)} and {pretty(right)}", line)


def compare(op: str, left, right, line: int):
    if lifted(left, right):
        return D.lift2(COMPARE[op], left, right)
    if op in ("==", "!="):
        eq = monty_eq(left, right)
        return eq if op == "==" else not eq
    try:
        return bool(COMPARE[op](order_key(left), order_key(right)))
    except TypeError:
        raise MontyError(f"cannot compare {pretty(left)} and {pretty(right)}", line)


def bits(value, op: str, line: int) -> int:
    """A number as the bit pattern it stands for. A fraction has no bits,
    so it is refused here rather than rounded into one silently."""
    if not isinstance(value, float) or not value.is_integer():
        raise MontyError(f"{op} wants whole numbers, got {pretty(value)}", line)
    return int(value)


def bitwise(op: str, left, right, line: int):
    a, b = bits(left, op, line), bits(right, op, line)
    if op in ("<<", ">>") and b < 0:
        raise MontyError(f"{op} wants a shift of 0 or more, got {pretty(right)}", line)
    return float(BITWISE[op](a, b))


# An operator whose meaning is a function of its own, rather than
# arithmetic or an ordering. Each takes the two values and a line.
SPECIAL = {
    "@": at_confidence,
    "~": similarity,
    "in": contains,
    "to": D.estimate,
}


def column_binary(op: str, left, right, line: int) -> Column:
    if op in ("and", "or"):
        combine = operator.and_ if op == "and" else operator.or_
        return lift(combine, left, right, line)
    if packed(left) and packed(right):
        plain = ARITH.get(op) or COMPARE[op]
        try:
            return lift(plain, left, right, line)
        except ZeroDivisionError:
            raise MontyError("division by zero", line) from None
    each = arith if op in ARITH else compare
    return lift(lambda a, b: each(op, a, b, line), left, right, line)


def binary(op: str, left, right, line: int):
    if (isinstance(left, Column) or isinstance(right, Column)) and op != "in":
        return column_binary(op, left, right, line)
    special = SPECIAL.get(op)
    if special is not None:
        return special(left, right, line)
    # One spelling, two operators. Conditioning takes a distribution on the
    # left and nothing else does, so the value decides.
    if op == "|" and isinstance(left, D.Dist):
        return D.given(left, right)
    if op in BITWISE:
        return bitwise(op, left, right, line)
    if op in ARITH:
        return arith(op, left, right, line)
    if op in COMPARE:
        return compare(op, left, right, line)
    raise MontyError(f"unknown operator {op!r}", line)


def match_lit(pat, value):
    if value is MISSING:
        return None
    expected = Duration(pat.value) if pat.kind == "dur" else pat.value
    return {} if monty_eq(value, expected) else None


def match_or(pat, value):
    for option in pat.options:
        bound = match_value(option, value)
        if bound is not None:
            return bound
    return None


def match_record(pat, value):
    if not isinstance(value, dict):
        return None
    out = {}
    for name, sub in pat.fields:
        if name not in value:
            return None
        bound = match_value(sub, value[name])
        if bound is None:
            return None
        out.update(bound)
    if pat.rest is not None:
        named = {name for name, _ in pat.fields}
        out[pat.rest.name] = {k: v for k, v in value.items() if k not in named}
    return out


def match_list(pat, value):
    if not isinstance(value, list):
        return None
    least = len(pat.items)
    fits = len(value) >= least if pat.rest is not None else len(value) == least
    if not fits:
        return None
    out = {}
    for sub, item in zip(pat.items, value):
        bound = match_value(sub, item)
        if bound is None:
            return None
        out.update(bound)
    if pat.rest is not None:
        out[pat.rest.name] = value[least:]
    return out


def match_tuple(pat, value):
    if not isinstance(value, tuple) or len(value) != len(pat.items):
        return None
    out = {}
    for sub, item in zip(pat.items, value):
        bound = match_value(sub, item)
        if bound is None:
            return None
        out.update(bound)
    return out


MATCHERS = {
    A.PWild: lambda pat, value: {},
    A.PBind: lambda pat, value: {pat.name: value},
    A.PMissing: lambda pat, value: {} if value is MISSING else None,
    A.PLit: match_lit,
    A.POr: match_or,
    A.PRecord: match_record,
    A.PList: match_list,
    A.PTuple: match_tuple,
}


def match_value(pattern, value):
    """The bindings a refutable pattern takes from a value, or None."""
    matcher = MATCHERS.get(type(pattern))
    return matcher(pattern, value) if matcher is not None else None


def duration_arith(op: str, left, right, line: int):
    ls = seconds(left)
    rs = seconds(right)
    both = isinstance(left, Duration) and isinstance(right, Duration)
    if op in ("+", "-") and both:
        return Duration(ARITH[op](ls, rs))
    if op == "*" and not both:
        return Duration(ls * rs)
    if op == "/" and isinstance(left, Duration):
        return ls / rs if both else Duration(ls / rs)
    raise MontyError(f"cannot {op} {pretty(left)} and {pretty(right)}", line)


def hole_error(line: int) -> MontyError:
    """A hole is caught before the run starts and again if one is reached
    inside a function the checker never saw, so both say the same thing."""
    return MontyError(
        "cannot run a program with a typed hole",
        line,
        hint="ask `monty mentat` what fits here",
    )


class Interpreter:
    def __init__(self, path=None, loader=None):
        self.path = path  # this file, so `use` resolves relative to it
        self._loader = loader
        self.globals = Env()
        install_builtins(self.globals)
        self.types: dict[str, T.Type] = {}
        self.globals.types = self.types
        # None means "skip test blocks"; monty test sets it to a list.
        self.collect_tests: list | None = None
        self.hooks: list = []  # (kind, body) for before/after, in source order
        self._natives = _UNLOADED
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
            from .modules import load_native  # modules loads a package by running it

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
        before = set(self.checker.module)
        stmts = parse(src)
        if autouse:
            from .modules import autouse as _autouse  # modules imports the interpreter back

            stmts = _autouse(stmts, self.path, known=set(self.globals.vars))
        check = self.checker.check_program(stmts)
        if check.diags:
            raise MontyCheckError(check.diags)
        if check.holes:
            raise hole_error(check.holes[0].node.line)
        # Declare top-level names first, so a call may appear above the
        # function it names and a type may name one declared later. Twice,
        # because a declaration can depend on another; the first round is
        # tolerant and the second reports anything still unresolved.
        # Declarations are idempotent, so running them again below is safe.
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

    def exec(self, stmt, env: Env):  # noqa: C901 - one arm per statement kind
        match stmt:
            case A.Let():
                self.exec_let(stmt, env)
            case A.Assign(target=target, value=value):
                self.assign(target, self.eval(value, env), env)
            case A.FnDef(name=name, params=params, body=body):
                env.declare(name, self.closure(name, params, body, env))
            case A.TestDef():
                # `monty run` ignores tests; `monty test` sets collect_tests
                # to a list and runs what lands in it.
                if self.collect_tests is not None:
                    self.collect_tests.append(stmt)
            case A.Foreign(lib=lib, decls=decls):
                self.exec_foreign(lib, decls, env)
            case A.NativeType(name=name):
                self.types[name] = T.Opaque(name)
                self.native("type", name, stmt.line)
            case A.NativeFn(name=name):
                env.declare(name, Builtin(name, self.native("fn", name, stmt.line)))
            case A.Use(path=spec, alias=alias):
                self.exec_use(spec, alias, env)
            case A.Hook(body=body):
                if self.collect_tests is not None:
                    self.hooks.append((stmt.word, body))
            case A.Assert(expr=expr):
                self.exec_assert(stmt, expr, env)
            case A.AssertFails(body=body):
                self.exec_assert_fails(stmt, body, env)
            case A.If(cond=cond, then=then, other=other):
                if truthy(self.eval(cond, env), stmt.line):
                    self.exec_block(then, Env(env))
                elif other is not None:
                    self.exec_block(other, Env(env))
            case A.For():
                self.exec_for(stmt, env)
            case A.LetPattern(pattern=pattern, value=value):
                self.destructure(pattern, self.eval(value, env), env, stmt.line)
            case A.LetPair():
                self.exec_let_pair(stmt, env)
            case A.TypeDecl(name=name, type=t, tyvars=tyvars):
                self.declare_type(name, t, tyvars, stmt.line)
            case A.Break():
                raise BreakSignal()
            case A.Continue():
                raise ContinueSignal()
            case A.While():
                self.exec_while(stmt, env)
            case A.Return(value=value):
                raise ReturnSignal(None if value is None else self.eval(value, env))
            case A.ExprStmt(expr=expr):
                return self.eval(expr, env)
        return None

    def closure(self, name: str, params: list, body: list, env: Env) -> Closure:
        return Closure(
            name, [p.name for p in params], body, env,
            {p.name: p.default for p in params if p.default is not None},
            {i: p.pattern for i, p in enumerate(params) if p.pattern is not None},
            A.has_yield(body),
        )

    def exec_let(self, stmt, env: Env):
        result = self.eval(stmt.value, env)
        if stmt.ann is not None and isinstance(result, JsonValue):
            result = self.coerce(result, stmt.ann, stmt.value, stmt.line, env)
        if isinstance(result, Table) and stmt.ann is not None and not result.columns:
            # A row pushed later may carry more than the declared type, and
            # an empty table has no columns to say which fields to keep.
            result.wanted = self.declared_fields(stmt.ann, stmt.line, env)
        env.declare(stmt.name, result)

    def declared_fields(self, ann, line: int, env: Env) -> set | None:
        """The fields a Table annotation names. None where the row is a type
        parameter, which stands for no particular fields here."""
        try:
            row = self.resolve_type(ann, line, env).elem
        except MontyError:
            return None
        return {name for name, _ in row.fields} if isinstance(row, T.RecordT) else None

    def exec_let_pair(self, stmt, env: Env):
        got, issues = self.eval_pair(stmt.value, env)
        env.declare(stmt.first, got)
        env.declare(
            stmt.second,
            [{"path": path or "$", "message": message} for path, message in issues],
        )

    def exec_foreign(self, lib: str, decls: list, env: Env):
        for decl in decls:
            if isinstance(decl, A.ForeignStruct):
                self.types[decl.name] = ffi.monty_param(
                    ffi.Struct(decl.name, tuple(decl.fields))
                )
                continue
            specs = [spec for _, spec in decl.params]
            labels = [label for label, _ in decl.params]
            try:
                bound = ffi.bind(lib, decl.name, specs, decl.ret, self.path, labels)
            except MontyError as error:
                # The block names the library; the declaration names the
                # symbol, and that is the line the reader has to change.
                raise MontyError(error.message, decl.line, error.hint) from error
            env.declare(decl.name, Builtin(decl.name, bound))

    def exec_use(self, spec: str, alias: str, env: Env):
        module = self.loader.load(spec, self.path)
        env.declare(alias, Namespace(alias, {n: module.env.vars[n] for n in module.values}))
        for name, t in module.types.items():
            self.types[f"{alias}.{name}"] = t

    def declare_type(self, name: str, t, tyvars: list, line: int):
        try:
            if tyvars:
                body = T.resolve_named(t, self.types, {v: T.TVar(v) for v in tyvars})
                self.types[name] = T.AliasScheme(tyvars, body)
            else:
                self.types[name] = T.resolve_named(t, self.types)
        except ValueError as error:
            raise MontyError(str(error), line)

    def iterable(self, seq, line: int):
        """What a for loop walks. A string walks its characters."""
        if isinstance(seq, str):
            return list(seq)
        if not isinstance(seq, (list, Stream, MontyMap, MontySet, Table, Column)):
            raise MontyError(f"cannot loop over {pretty(seq)}", line)
        return seq

    def loop_env(self, stmt, item, env: Env) -> Env:
        """A fresh scope holding one round's binding."""
        inner = Env(env)
        self.destructure(stmt.target, item, inner, stmt.line)
        return inner

    def exec_for(self, stmt, env: Env):
        for item in self.iterable(self.eval(stmt.iterable, env), stmt.line):
            try:
                self.exec_block(stmt.body, self.loop_env(stmt, item, env))
            except BreakSignal:
                break
            except ContinueSignal:
                pass

    def exec_while(self, stmt, env: Env):
        rounds = 0
        while truthy(self.eval(stmt.cond, env), stmt.line):
            try:
                self.exec_block(stmt.body, Env(env))
            except BreakSignal:
                break
            except ContinueSignal:
                pass
            rounds += 1
            if rounds > LOOP_LIMIT:
                raise MontyError("this loop does not end", stmt.line)

    def exec_block(self, stmts: list, env: Env):
        for stmt in stmts:
            self.exec(stmt, env)

    def exec_assert(self, stmt, expr, env: Env):
        if truthy(self.eval(expr, env), stmt.line):
            return
        raise MontyError(self.assert_detail(expr, env), stmt.line)

    def exec_assert_fails(self, stmt, body, env: Env):
        try:
            self.exec_block(body, Env(env))
        except MontyError:
            return  # the failure is what the assertion wanted
        raise MontyError("this block was expected to fail, and did not", stmt.line)

    def assert_detail(self, expr, env: Env) -> str:
        """A failed assertion shows its own source, and for a comparison the
        two values that did not relate as claimed."""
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
            left, right = self.eval(node.left, env), self.eval(node.right, env)
            if isinstance(node, A.Near) and isinstance(left, M.MImage):
                lines.extend(self.pixel_detail(node, left, right, env))
            else:
                lines.append(f"  left:  {pretty_block(left)}")
                lines.append(f"  right: {pretty_block(right)}")
        elif node is not expr:
            lines.append(f"  {render(node)} is false")
        return "\n".join(lines)

    def pixel_detail(self, node, left, right, env: Env) -> list:
        """Two images print their filenames, which tells a reader nothing.
        What a failed comparison owes them is how many pixels differ and
        where the worst one is."""
        within = self.eval(node.within, env) if node.within is not None else 0
        report = left.compare(right, within)
        gap = pretty(float(within))
        x, y = report["at"]
        counted = f"  {report['differ']} of {report['total']} pixels differ by more than {gap}"
        worst = f"  worst at {x},{y}: {pretty(report['left'])} against {pretty(report['right'])}"
        return [counted, worst]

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
                case A.Continue():
                    raise ContinueSignal()
                case A.While():
                    yield from self.gen_while(stmt, env)
                case A.For():
                    yield from self.gen_for(stmt, env)
                case _:
                    self.exec(stmt, env)

    def gen_while(self, stmt, env: Env):
        try:
            while truthy(self.eval(stmt.cond, env), stmt.line):
                try:
                    yield from self.exec_gen(stmt.body, Env(env))
                except ContinueSignal:
                    pass
        except BreakSignal:
            pass

    def gen_for(self, stmt, env: Env):
        try:
            for item in self.iterable(self.eval(stmt.iterable, env), stmt.line):
                try:
                    yield from self.exec_gen(stmt.body, self.loop_env(stmt, item, env))
                except ContinueSignal:
                    pass
        except BreakSignal:
            pass

    def assign(self, target, value, env: Env):
        match target:
            case A.Name(ident=ident):
                env.set(ident, value)
            case A.Index(obj=obj, index=index):
                cell = self.table_cell(obj, index, env, target.line)
                if cell is not None:
                    table, name, spot = cell
                    table.put(name, spot, value)
                    return
                container = self.eval(obj, env)
                key = self.eval(index, env)
                if isinstance(container, Table):
                    container.put_row(self.list_index(container, key, target.line), value)
                elif isinstance(container, list):
                    container[self.list_index(container, key, target.line)] = value
                elif isinstance(container, MontyMap):
                    container.items[key] = value
                elif isinstance(container, dict):
                    container[key] = value
                else:
                    raise MontyError(f"cannot assign into {pretty(container)}", target.line)
            case A.Attr(obj=obj, name=name):
                if isinstance(obj, A.Index):
                    # `t[i].x` would write into a row built for the asking,
                    # so the table takes the write itself.
                    owner = self.eval(obj.obj, env)
                    key = self.eval(obj.index, env)
                    if isinstance(owner, Table):
                        owner.put(name, self.list_index(owner, key, target.line), value)
                        return
                    container = self.item(owner, key, obj.line)
                else:
                    container = self.eval(obj, env)
                if isinstance(container, Table):
                    container.put_column(name, value, target.line)
                    return
                if isinstance(container, Namespace):
                    raise MontyError(
                        f"cannot assign into the module {container.name!r}", target.line
                    )
                if isinstance(container, dict):
                    container[name] = value
                else:
                    raise MontyError(f"cannot assign into {pretty(container)}", target.line)

    def table_cell(self, obj, index, env: Env, line: int):
        """The table, field and row that `t.x[i]` or `t[i]["x"]` names, or
        None when it names something else. Going through the column instead
        would lend its buffer, and the next write would copy all of it."""
        if isinstance(obj, A.Attr) and isinstance(obj.obj, A.Name):
            table, name, spot = env.find(obj.obj.ident), obj.name, index
        elif isinstance(obj, A.Index) and isinstance(obj.obj, A.Name) and isinstance(index, A.Str):
            table, name, spot = env.find(obj.obj.ident), index.value, obj.index
        else:
            return None
        if not isinstance(table, Table) or name not in table.columns:
            return None
        key = self.eval(spot, env)
        if isinstance(key, Column):
            return None
        return table, name, self.list_index(table, key, line)

    def list_index(self, seq, key, line: int) -> int:
        if not isinstance(key, (int, float)) or (isinstance(key, float) and not key.is_integer()):
            raise MontyError("list index must be a whole number", line)
        i = int(key)
        if not -len(seq) <= i < len(seq):
            raise MontyError(f"index {i} out of range for length {len(seq)}", line)
        return i

    def eval(self, node, env: Env):  # noqa: C901 - one arm per expression kind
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
            case A.Hole():
                raise hole_error(node.line)
            case A.FString(parts=parts):
                return self.fstring(parts, env)
            case A.FnExpr(params=params, body=body):
                return self.closure("fn", params, body, env)
            case A.Name(ident=ident):
                return env.get(ident, node.line)
            case A.ListLit(items=items):
                return [self.eval(x, env) for x in items]
            case A.TupleLit(items=items):
                return tuple(self.eval(x, env) for x in items)
            case A.RecordLit(fields=fields):
                return self.record(fields, env)
            case A.Unary():
                return self.eval_unary(node, env)
            case A.As():
                return self.eval_as(node, env)
            case A.Near():
                return self.eval_near(node, env)
            case A.Binary():
                return self.eval_binary(node, env)
            case A.Call(fn=fn, args=args, named=named):
                return self.call(
                    self.eval(fn, env),
                    [self.eval(a, env) for a in args],
                    {k: self.eval(v, env) for k, v in named},
                    node.line,
                    piped=node.piped,
                )
            case A.Method():
                return self.eval_method(node, env)
            case A.Attr():
                return self.eval_attr(node, env)
            case A.Index():
                return self.eval_index(node, env)
            case A.Pick():
                return self.eval_pick(node, env)
            case A.IfExpr(cond=cond, then=then, other=other):
                branch = then if truthy(self.eval(cond, env), node.line) else other
                return self.eval(branch, env)
            case A.Match():
                return self.eval_match(node, env)
            case A.Slice():
                return self.eval_slice(node, env)
        raise MontyError(f"cannot evaluate {type(node).__name__}", getattr(node, "line", 0))

    def fstring(self, parts: list, env: Env) -> str:
        out = []
        for kind, part in parts:
            if kind == "text":
                out.append(part.value)
                continue
            value = self.eval(part, env)
            out.append(value if isinstance(value, str) else pretty(value))
        return "".join(out)

    def record(self, fields: list, env: Env) -> dict:
        out = {}
        for name, node in fields:
            value = self.eval(node, env)
            if name is not None:
                out[name] = value
            elif isinstance(value, dict):
                out.update(value)
            else:
                raise MontyError(f"can only spread a record, got {pretty(value)}", node.line)
        return out

    def eval_unary(self, node, env: Env):
        value = self.eval(node.operand, env)
        if node.op == "~":
            return float(~bits(value, "~", node.line))
        if node.op != "-":
            if isinstance(value, D.Dist):
                return D.lift1(operator.not_, value)
            if isinstance(value, Column):
                return Column([not v for v in value])
            return not truthy(value, node.line)
        if isinstance(value, D.Dist):
            return D.lift1(operator.neg, value)
        if isinstance(value, Column):
            return lift(operator.mul, value, -1.0, node.line) if packed(value) else lift(
                lambda v, by: duration_arith("*", v, by, node.line), value, -1.0, node.line
            )
        if isinstance(value, (int, float)):
            return -value
        raise MontyError(f"cannot negate {pretty(value)}", node.line)

    def eval_near(self, node, env: Env):
        left = self.eval(node.left, env)
        right = self.eval(node.right, env)
        within = self.eval(node.within, env) if node.within is not None else None
        if isinstance(left, Column) or isinstance(right, Column):
            return lift(lambda a, b: _near(a, b, within), left, right, node.line)
        if lifted(left, right):
            return D.lift2(lambda a, b: _near(a, b, within), left, right)
        return _near(left, right, within)

    def eval_binary(self, node, env: Env):
        if node.op == "??":
            left = self.eval(node.left, env)
            return self.eval(node.right, env) if left is MISSING else left
        if node.op in ("and", "or"):
            return self.eval_logical(node, env)
        return binary(node.op, self.eval(node.left, env), self.eval(node.right, env), node.line)

    def eval_logical(self, node, env: Env):
        """`and` and `or` stop early, so the right side runs only when the
        left does not settle the answer. A distribution settles nothing,
        so both sides are lifted and every combination is weighed."""
        wants = node.op == "and"
        left = self.eval(node.left, env)
        if isinstance(left, D.Dist):
            combine = (
                (lambda a, b: bool(a) and bool(b)) if wants
                else (lambda a, b: bool(a) or bool(b))
            )
            return D.lift2(combine, left, self.eval(node.right, env))
        if isinstance(left, Column):
            return column_binary(node.op, left, self.eval(node.right, env), node.line)
        if truthy(left, node.line) != wants:
            return not wants
        right = self.eval(node.right, env)
        return right if isinstance(right, D.Dist) else truthy(right, node.line)

    def eval_method(self, node, env: Env):
        target = self.eval(node.obj, env)
        if node.name == "ask" and len(node.args) == 1 and not node.named:
            # ask(Order) names a type, not a value, so the argument is
            # resolved as a type before it is evaluated as one.
            asked = self.type_for(node.args[0], env)
            if isinstance(asked, T.RecordT):
                return self.method(target, node.name, [asked], {}, node.line, env)
        return self.method(
            target,
            node.name,
            [self.eval(a, env) for a in node.args],
            {k: self.eval(v, env) for k, v in node.named},
            node.line,
            env,
            node.piped,
        )

    def eval_attr(self, node, env: Env):
        target = self.eval(node.obj, env)
        if isinstance(target, Namespace):
            if node.name not in target.fields:
                raise MontyError(f"module {target.name!r} has no {node.name!r}", node.line)
            return target.fields[node.name]
        if isinstance(target, dict):
            if node.name not in target:
                raise MontyError(f"record has no field {node.name!r}", node.line)
            return target[node.name]
        if isinstance(target, Table):
            return target.column(node.name)
        if isinstance(target, (M.MImage, M.Colour)):
            try:
                return target.attr(node.name)
            except MontyError as error:
                raise MontyError(error.message, node.line, error.hint) from None
        raise MontyError(f"{pretty(target)} has no field {node.name!r}", node.line)

    def eval_index(self, node, env: Env):
        cell = self.table_cell(node.obj, node.index, env, node.line)
        if cell is not None:
            table, name, spot = cell
            return table.columns[name][spot]
        return self.item(self.eval(node.obj, env), self.eval(node.index, env), node.line)

    def item(self, container, key, line: int):
        if isinstance(container, (Table, Column)):
            if isinstance(key, Column):
                kept = spots(key, len(container), line)
                return container.at(kept) if isinstance(container, Table) else Column(
                    gather(container.data, kept)
                )
            spot = self.list_index(container, key, line)
            return container.row(spot) if isinstance(container, Table) else container.data[spot]
        if isinstance(container, (list, str, tuple)):
            return container[self.list_index(container, key, line)]
        if isinstance(container, MontyMap):
            if key not in container.items:
                raise MontyError(f"the map has no key {pretty(key)}", line)
            return container.items[key]
        if isinstance(container, dict):
            if key not in container:
                raise MontyError(f"record has no field {key!r}", line)
            return container[key]
        if isinstance(container, M.MImage):
            return container.index(key)
        raise MontyError(f"cannot index {pretty(container)}", line)

    def eval_pick(self, node, env: Env):
        """Two keys read an image. An axis given as an index drops out of
        the result, so this returns a pixel, a row, a column or a view."""
        target = self.eval(node.obj, env)
        if not isinstance(target, M.MImage):
            raise MontyError(f"cannot read pixels out of {pretty(target)}", node.line)
        x, y = self.axis(node.x, env), self.axis(node.y, env)
        spans = (isinstance(x, M.Span), isinstance(y, M.Span))
        if spans == (False, False):
            return target.at(x, y, node.line)
        if spans == (True, False):
            return target.row(x, y, node.line)
        if spans == (False, True):
            return target.column(x, y, node.line)
        return target.view(x, y, node.line)

    def axis(self, part, env: Env):
        if not isinstance(part, A.Span):
            return self.eval(part, env)
        return M.Span(
            None if part.start is None else self.eval(part.start, env),
            None if part.stop is None else self.eval(part.stop, env),
        )

    def eval_match(self, node, env: Env):
        value = self.eval(node.subject, env)
        for arm in node.arms:
            inner = self.arm_env(arm, value, env)
            if inner is None:
                continue
            if isinstance(arm.body, list):
                result = None
                for stmt in arm.body:
                    result = self.exec(stmt, inner)
                return result
            return self.eval(arm.body, inner)
        raise MontyError(f"no arm matched {pretty(value)}", node.line)

    def arm_env(self, arm, value, env: Env):
        """The scope an arm's body runs in, or None if the arm declines
        the value. A guard runs inside that scope, so it can read the
        names the pattern just bound."""
        bound = match_value(arm.pattern, value)
        if bound is None:
            return None
        inner = Env(env)
        for name, item in bound.items():
            inner.declare(name, item)
        if arm.guard is not None and not truthy(self.eval(arm.guard, inner), arm.line):
            return None
        return inner

    def eval_slice(self, node, env: Env):
        container = self.eval(node.obj, env)
        start = None if node.start is None else self.eval(node.start, env)
        stop = None if node.stop is None else self.eval(node.stop, env)
        if isinstance(container, (list, str)):
            # A slice clamps where a single index refuses, because an empty
            # range has an obvious answer and a missing element has none.
            # That is what take and drop already do.
            return container[whole_or_none(start, "a slice bound", node.line):
                             whole_or_none(stop, "a slice bound", node.line)]
        if isinstance(container, (Table, Column)):
            cut = slice(whole_or_none(start, "a slice bound", node.line),
                        whole_or_none(stop, "a slice bound", node.line))
            if isinstance(container, Column):
                return Column(container.data[cut])
            return container.part(lambda data: data[cut])
        if isinstance(container, (M.MAudio, M.MVideo)):
            return container.slice(start, stop)
        raise MontyError(f"cannot slice {pretty(container)}", node.line)

    def type_for(self, node, env: Env):
        """A Name argument that denotes a type rather than a value."""
        if not isinstance(node, A.Name):
            return None
        try:
            env.get(node.ident, node.line)
            return None
        except MontyError:
            pass
        declared = env.declared_types()
        if node.ident in declared:
            return declared[node.ident]
        return TYPE_NAMES.get(node.ident)

    def resolve_type(self, t, line: int, env: Env) -> T.Type:
        try:
            return T.resolve_named(t, env.declared_types())
        except ValueError as error:
            raise MontyError(str(error), line)

    def coerce(self, value, ann, expr, line: int, env: Env, optional: bool = False):
        """The conversion behind `as`, shared with an annotated let, so both
        report the same failure."""
        t = self.resolve_type(ann, line, env)
        if T.numeric(t) and isinstance(value, str):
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
        source = Formatter("").expression(expr)
        name = T.pretty_type(ann)
        raise V.conversion_error(value, t, issues, source, name, line)

    def eval_as(self, node: A.As, env: Env):
        value = self.eval(node.expr, env)
        return self.coerce(value, node.type, node.expr, node.line, env, node.optional)

    def eval_sift(self, expr, t, env: Env, line: int):
        value = self.eval(expr, env)
        resolved = self.resolve_type(t, line, env)
        elem = resolved.elem if isinstance(resolved, (T.ListT, T.TableT)) else resolved
        try:
            if not isinstance(resolved, T.TableT):
                return V.sift(value, elem)
            data = value.data if isinstance(value, JsonValue) else value
            rows = V.table_rows(data)
            good, issues = V.sift(data if rows is None else rows, elem)
            return Table.of_rows(good), issues
        except MontyError as error:
            raise MontyError(error.message, line, error.hint)

    def eval_pair(self, node: A.As, env: Env):
        """let value, issues = expr as T. A list type converts row by row
        and keeps the good ones; any other type converts once and yields
        missing when it does not fit."""
        resolved = self.resolve_type(node.type, node.line, env)
        if isinstance(resolved, (T.ListT, T.TableT)):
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
                self.destructure_list(items, rest, value, env, line)
            case A.PTuple(items=items):
                if not isinstance(value, tuple) or len(value) != len(items):
                    raise MontyError(f"cannot destructure {pretty(value)} as a tuple", line)
                for sub, item in zip(items, value):
                    self.destructure(sub, item, env, line)

    def destructure_list(self, items, rest, value, env: Env, line: int):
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

    def guarded(self, fn, name: str, args: list, kwargs: dict, line: int):
        """A Python callable standing behind a monty name. A TypeError or a
        ValueError out of it is a mistake in the monty call, not a crash."""
        try:
            return fn(*args, **kwargs)
        except MontyError:
            raise
        except (TypeError, ValueError) as error:
            raise MontyError(f"{name}: {error}", line)

    def call(self, fn, args: list, kwargs: dict, line: int, piped: A.Pipe = A.Pipe.NONE):
        if isinstance(fn, Builtin):
            if getattr(fn.fn, "wants_interpreter", False):
                # A native that calls back into monty, which is how a
                # package wraps a closure in a transaction.
                args = [self, line, *args]
            return self.guarded(fn.fn, fn.name, args, kwargs, line)
        if isinstance(fn, Closure):
            return self.call_closure(fn, args, kwargs, line, piped)
        raise MontyError(f"{pretty(fn)} is not callable", line)

    def slotted(self, fn, args: list, kwargs: dict, line: int, piped: A.Pipe = A.Pipe.NONE) -> dict:
        """Each argument against the parameter position it fills."""
        if len(args) > len(fn.params):
            # A pipe put one argument there that the author did not write,
            # so the count they see and the count reported differ by one.
            counting = ", counting the piped value" if piped else ""
            raise MontyError(
                f"{fn.name} wants at most {len(fn.params)} arguments,"
                f" got {len(args)}{counting}",
                line,
            )
        values = dict(enumerate(args))
        for key, value in kwargs.items():
            if key not in fn.params:
                raise MontyError(f"{fn.name} has no parameter {key!r}", line)
            at = fn.params.index(key)
            if at in values:
                raise MontyError(f"parameter {key!r} is given twice", line)
            values[at] = value
        return values

    def call_env(self, fn, args: list, kwargs: dict, line: int, piped: A.Pipe = A.Pipe.NONE) -> Env:
        """The scope a closure's body runs in. A default is evaluated in the
        closure's own scope, so it can name what was in view where the
        function was written."""
        values = self.slotted(fn, args, kwargs, line, piped)
        defaults = fn.defaults or {}
        env = Env(fn.env)
        for at, param in enumerate(fn.params):
            if at not in values:
                if param not in defaults:
                    raise MontyError(f"{fn.name} is missing argument {param or at + 1!r}", line)
                values[at] = self.eval(defaults[param], Env(fn.env))
            pattern = (fn.patterns or {}).get(at)
            if pattern is not None:
                self.destructure(pattern, values[at], env, line)
            else:
                env.declare(param, values[at])
        return env

    def call_closure(self, fn, args: list, kwargs: dict, line: int, piped: A.Pipe = A.Pipe.NONE):
        env = self.call_env(fn, args, kwargs, line, piped)
        if fn.is_generator:
            def gen():
                try:
                    yield from self.exec_gen(fn.body, env)
                except ReturnSignal:
                    return

            return Stream(f"{fn.name}()", gen())
        try:
            self.exec_block(fn.body, env)
        except ReturnSignal as signal:
            return signal.value
        return None

    def method(self, target, name: str, args: list, kwargs: dict, line: int,
               env: Env, piped: A.Pipe = A.Pipe.NONE):
        if isinstance(target, (Namespace, dict)):
            return self.field_method(target, name, args, kwargs, line, env, piped)
        handler = getattr(target, "m_" + name, None)
        if handler is not None:
            return self.guarded(handler, name, args, kwargs, line)
        # Arity is part of the guard, not the body, so "a".lower(1) reads
        # as no such method rather than as a bad call to one.
        if isinstance(target, str):
            entry = STRING_METHODS.get(name)
            if entry is not None and len(args) in entry[0]:
                return entry[1](target, name, args, line)
        if isinstance(target, list):
            entry = LIST_METHODS.get(name)
            if entry is not None and len(args) in entry[0]:
                return entry[1](self, target, name, args, kwargs, line)
        if isinstance(target, (Table, Column)):
            table = TABLE_METHODS if isinstance(target, Table) else COLUMN_METHODS
            entry = table.get(name)
            if entry is not None and len(args) in entry[0]:
                return entry[1](self, target, name, args, kwargs, line)
        if isinstance(target, Stream):
            entry = STREAM_METHODS.get(name)
            if entry is not None and len(args) in entry[0]:
                return entry[1](self, target, name, args, kwargs, line)
        raise MontyError(f"{pretty(target)} has no method {name!r}", line)

    def field_method(self, target, name: str, args: list, kwargs: dict, line: int,
                     env: Env, piped: A.Pipe = A.Pipe.NONE):
        fields = target.fields if isinstance(target, Namespace) else target
        if name in fields:
            return self.call(fields[name], args, kwargs, line, piped)
        what = f"module {target.name!r}" if isinstance(target, Namespace) else "record"
        raise MontyError(f"{what} has no {name!r}", line)


def str_title(target: str) -> str:
    # A word starts after whitespace and nowhere else, so the apostrophe in
    # "don't" is not one and the tail of a word is left as it was written.
    return re.sub(r"(?<!\S)\S", lambda m: m.group().upper(), target)


PLAIN_STR = {
    "lower": str.lower,
    "upper": str.upper,
    "trim": str.strip,
    "trim_start": str.lstrip,
    "trim_end": str.rstrip,
    "lines": str.splitlines,
    "words": str.split,
    "chars": list,
    "reverse": lambda s: s[::-1],
    "title": str_title,
}


def str_plain(target: str, name: str, args: list, line: int):
    return PLAIN_STR[name](target)


def str_split(target: str, name: str, args: list, line: int):
    sep = args[0]
    if not isinstance(sep, str) or not sep:
        raise MontyError("split wants a non-empty separator string", line)
    return target.split(sep)


def str_search(target: str, name: str, args: list, line: int):
    try:
        found = re.search(str(args[0]), target)
    except re.error as error:
        raise MontyError(f"bad pattern: {error}", line) from None
    if name == "matches":
        return found is not None
    return found.group(0) if found is not None else MISSING


def str_find_all(target: str, name: str, args: list, line: int):
    try:
        # The whole match, not the groups: a pattern that captures still has
        # to answer with the str[] its signature promises.
        found = re.finditer(str(args[0]), target)
        if name == "count_matches":
            return float(sum(1 for _ in found))
        return [m.group(0) for m in found]
    except re.error as error:
        raise MontyError(f"bad pattern: {error}", line) from None


def str_contains(target: str, name: str, args: list, line: int):
    return str(args[0]) in target


def str_count(target: str, name: str, args: list, line: int):
    # A string's elements are substrings, so counting takes one of those
    # rather than the predicate a list's count takes.
    needle = args[0]
    if not isinstance(needle, str) or not needle:
        raise MontyError("count wants a non-empty string to look for", line)
    return float(target.count(needle))


def str_replace(target: str, name: str, args: list, line: int):
    return target.replace(str(args[0]), str(args[1]))


def str_edge(target: str, name: str, args: list, line: int):
    probe = target.startswith if name == "starts_with" else target.endswith
    return probe(str(args[0]))


def str_index_of(target: str, name: str, args: list, line: int):
    position = target.find(str(args[0]))
    return MISSING if position < 0 else float(position)


def whole(value, what: str, line: int) -> int:
    if not isinstance(value, float) or not value.is_integer() or value < 0:
        raise MontyError(f"{what}, got {pretty(value)}", line)
    return int(value)


def whole_or_none(value, what: str, line: int) -> int | None:
    """A slice bound, where an absent one means the end of the sequence and
    a negative one counts back from it."""
    if value is None:
        return None
    if not isinstance(value, (int, float)) or not float(value).is_integer():
        raise MontyError(f"{what} must be a whole number, got {pretty(value)}", line)
    return int(value)


def str_repeat(target: str, name: str, args: list, line: int):
    return target * whole(args[0], "repeat wants a whole number of copies", line)


def str_pad(target: str, name: str, args: list, line: int):
    width = whole(args[0], f"{name} wants a whole width", line)
    fill = args[1] if len(args) == 2 else " "
    if not isinstance(fill, str) or len(fill) != 1:
        raise MontyError(f"{name} wants a single fill character, got {pretty(fill)}", line)
    pad = target.rjust if name == "pad_start" else target.ljust
    return pad(width, fill)


# A string method, as the argument counts it accepts and its body. A call
# with any other count is no such method, which is what a reader who
# mistyped a method name needs to hear first.
def dispatch(recv: str, handlers: dict) -> dict:
    """Pair each handler with the argument counts its declared signature
    allows. A method missing from that table fails here at import, which
    is the point: there is nowhere else to write its shape down."""
    return {name: (SIGNATURES[(recv, name)].arities, fn) for name, fn in handlers.items()}


STRING_METHODS = dispatch(
    "str",
    {
        **dict.fromkeys(PLAIN_STR, str_plain),
        "split": str_split,
        "matches": str_search,
        "search": str_search,
        "replace": str_replace,
        "starts_with": str_edge,
        "ends_with": str_edge,
        "index_of": str_index_of,
        "repeat": str_repeat,
        "pad_start": str_pad,
        "pad_end": str_pad,
        "contains": str_contains,
        "count": str_count,
        "find_all": str_find_all,
        "count_matches": str_find_all,
    },
)


def list_join(interp, target, name, args, kwargs, line):
    return args[0].join(target)


def list_map(interp, target, name, args, kwargs, line):
    return [interp.call(args[0], [x], {}, line) for x in target]


def list_filter(interp, target, name, args, kwargs, line):
    return [x for x in target if truthy(interp.call(args[0], [x], {}, line), line)]


def list_reduce(interp, target, name, args, kwargs, line):
    acc = args[1]
    for item in target:
        acc = interp.call(args[0], [acc, item], {}, line)
    return acc


def list_tally(interp, target, name, args, kwargs, line):
    """How many times each value appears, commonest first. Ties keep the
    order they were first seen, so the result is stable enough to assert
    on. This is hist() for exact values."""
    counts: dict = {}
    for item in target:
        try:
            counts[item] = counts.get(item, 0) + 1
        except TypeError:
            raise MontyError(f"tally cannot count {pretty(item)}", line) from None
    ordered = sorted(counts.items(), key=lambda pair: -pair[1])
    return [{"value": value, "count": float(n)} for value, n in ordered]


def order_key(value):
    """Durations carry their length in a field, so ordering reads it out.
    A tuple unwraps position by position, which is the whole of what gives
    it an order."""
    if isinstance(value, Duration):
        return value.seconds
    if isinstance(value, tuple):
        return tuple(order_key(part) for part in value)
    return value


def list_sort(interp, target, name, args, kwargs, line):
    by = kwargs.get("by")
    # reverse= rather than a negated key, so equal elements keep the order
    # they were written in whichever way the sort runs.
    desc = kwargs.get("desc") is True
    if by is None:
        return sorted(target, key=order_key, reverse=desc)
    return sorted(target, key=lambda x: order_key(interp.call(by, [x], {}, line)), reverse=desc)


def list_reverse(interp, target, name, args, kwargs, line):
    return target[::-1]


def list_contains(interp, target, name, args, kwargs, line):
    return any(monty_eq(item, args[0]) for item in target)


def list_index_of(interp, target, name, args, kwargs, line):
    for position, item in enumerate(target):
        if monty_eq(item, args[0]):
            return float(position)
    return MISSING


def list_end(interp, target, name, args, kwargs, line):
    if not target:
        return MISSING
    return target[0] if name == "first" else target[-1]


def list_find(interp, target, name, args, kwargs, line):
    for item in target:
        if truthy(interp.call(args[0], [item], {}, line), line):
            return item
    return MISSING


def list_any(interp, target, name, args, kwargs, line):
    return any(truthy(interp.call(args[0], [x], {}, line), line) for x in target)


def list_all(interp, target, name, args, kwargs, line):
    return all(truthy(interp.call(args[0], [x], {}, line), line) for x in target)


def list_count(interp, target, name, args, kwargs, line):
    hits = [x for x in target if truthy(interp.call(args[0], [x], {}, line), line)]
    return float(len(hits))


def list_unique(interp, target, name, args, kwargs, line):
    by = kwargs.get("by")
    out: list = []
    keys: list = []
    for item in target:
        key = item if by is None else interp.call(by, [item], {}, line)
        if not any(monty_eq(key, seen) for seen in keys):
            keys.append(key)
            out.append(item)
    return out


def list_compact(interp, target, name, args, kwargs, line):
    return [item for item in target if item is not MISSING]


def list_flatten(interp, target, name, args, kwargs, line):
    return [item for inner in target for item in inner]


def list_flat_map(interp, target, name, args, kwargs, line):
    out: list = []
    for item in target:
        piece = interp.call(args[0], [item], {}, line)
        if not isinstance(piece, list):
            raise MontyError(f"flat_map wants a function returning a list, got {pretty(piece)}", line)
        out.extend(piece)
    return out


def run_size(args, name: str, what: str, line: int) -> int:
    """A count with no meaning at zero. A run of nothing and a step that
    never advances have no answer to give, so both are refused here rather
    than left to the slice that would raise its own error."""
    size = whole(args[0], f"{name} wants a whole {what}", line)
    if size == 0:
        raise MontyError(f"{name} wants a {what} of at least 1", line)
    return size


def list_chunk(interp, target, name, args, kwargs, line):
    by = kwargs.get("by")
    if by is None:
        size = run_size(args, "chunk", "size", line)
        return [target[at:at + size] for at in range(0, len(target), size)]
    out: list = []
    last = None
    for item in target:
        key = interp.call(by, [item], {}, line)
        if not out or not monty_eq(key, last):
            out.append([])
        out[-1].append(item)
        last = key
    return out


def list_windows(interp, target, name, args, kwargs, line):
    size = run_size(args, "windows", "size", line)
    return [target[at:at + size] for at in range(len(target) - size + 1)]


def list_pairs(interp, target, name, args, kwargs, line):
    return [[a, b] for a, b in itertools.pairwise(target)]


def list_stride(interp, target, name, args, kwargs, line):
    return target[:: run_size(args, "stride", "step", line)]


def list_take(interp, target, name, args, kwargs, line):
    count = whole(args[0], f"{name} wants a whole count", line)
    return target[:count] if name == "take" else target[count:]


def list_push(interp, target, name, args, kwargs, line):
    target.append(args[0])


def list_sum(interp, target, name, args, kwargs, line):
    return float(sum(target))


def list_sum_by(interp, target, name, args, kwargs, line):
    return float(sum(interp.call(args[0], [x], {}, line) for x in target))


def list_extreme(interp, target, name, args, kwargs, line):
    if not target:
        return MISSING
    pick = min if name == "min" else max
    return pick(target, key=order_key)


def list_extreme_by(interp, target, name, args, kwargs, line):
    # Both builtins keep the first of an equal run, so a tie reads the same
    # way sort(by:) would leave it.
    if not target:
        return MISSING
    pick = min if name == "min_by" else max
    return pick(target, key=lambda x: order_key(interp.call(args[0], [x], {}, line)))


# A list method takes a closure, so its body can return nil legitimately.
# The name and the count decide it here, before the body is reached.
LIST_METHODS = dispatch(
    "T[]",
    {
        "join": list_join,
        "map": list_map,
        "filter": list_filter,
        "reduce": list_reduce,
        "tally": list_tally,
        "sort": list_sort,
        "reverse": list_reverse,
        "contains": list_contains,
        "index_of": list_index_of,
        "first": list_end,
        "last": list_end,
        "find": list_find,
        "any": list_any,
        "all": list_all,
        "count": list_count,
        "unique": list_unique,
        "compact": list_compact,
        "flatten": list_flatten,
        "flat_map": list_flat_map,
        "chunk": list_chunk,
        "windows": list_windows,
        "pairs": list_pairs,
        "stride": list_stride,
        "take": list_take,
        "drop": list_take,
        "sum": list_sum,
        "sum_by": list_sum_by,
        "min": list_extreme,
        "max": list_extreme,
        "min_by": list_extreme_by,
        "max_by": list_extreme_by,
        "push": list_push,
    },
)


def table_sort(interp, target, name, args, kwargs, line):
    keys = [order_key(interp.call(kwargs["by"], [row], {}, line)) for row in target]
    order = sorted(range(len(keys)), key=keys.__getitem__, reverse=kwargs.get("desc") is True)
    return target.at(order)


def table_group_by(interp, target, name, args, kwargs, line):
    groups: dict = {}
    for spot, row in enumerate(target):
        groups.setdefault(interp.call(args[0], [row], {}, line), []).append(spot)
    return MontyMap({key: target.at(kept) for key, kept in groups.items()})


TABLE_METHODS = dispatch(
    "Table[T]", {**TABLE_BODIES, "sort": table_sort, "group_by": table_group_by}
)


def column_extreme(interp, target, name, args, kwargs, line):
    return list_extreme(interp, target.data, name, args, kwargs, line)


COLUMN_METHODS = dispatch(
    "Column[T]", {**COLUMN_BODIES, "min": column_extreme, "max": column_extreme}
)


# A stream method returns another stream and pulls nothing until that one
# is pulled, so a chain over an endless source stays lazy to the end.


def stream_take(interp, target, name, args, kwargs, line):
    count = whole(args[0], "take wants a whole count", line)
    return Stream(f"{target.label} take {count}", itertools.islice(target.gen, count))


def stream_map(interp, target, name, args, kwargs, line):
    f = args[0]
    return Stream(f"{target.label} map", (interp.call(f, [x], {}, line) for x in target.gen))


def stream_filter(interp, target, name, args, kwargs, line):
    f = args[0]
    return Stream(f"{target.label} filter", (x for x in target.gen if interp.call(f, [x], {}, line)))


def stream_take_while(interp, target, name, args, kwargs, line):
    f = args[0]
    kept = itertools.takewhile(lambda x: interp.call(f, [x], {}, line), target.gen)
    return Stream(f"{target.label} take_while", kept)


def stream_drop_while(interp, target, name, args, kwargs, line):
    f = args[0]
    rest = itertools.dropwhile(lambda x: interp.call(f, [x], {}, line), target.gen)
    return Stream(f"{target.label} drop_while", rest)


def stream_enumerate(interp, target, name, args, kwargs, line):
    numbered = ({"at": float(i), "value": x} for i, x in enumerate(target.gen))
    return Stream(f"{target.label} enumerate", numbered)


def stream_collect(interp, target, name, args, kwargs, line):
    return list(target.gen)


STREAM_METHODS = dispatch(
    "Stream[T]",
    {
        "take": stream_take,
        "map": stream_map,
        "filter": stream_filter,
        "take_while": stream_take_while,
        "drop_while": stream_drop_while,
        "enumerate": stream_enumerate,
        "collect": stream_collect,
    },
)


def _range(start, stop=None, step=1.0):
    """Counting down needs the step spelled out. `range(5, 0)` is empty
    here as it is everywhere else, and quietly reversing it would hide the
    day a computed bound crosses over."""
    if stop is None:
        start, stop = 0.0, start
    if not float(start).is_integer() or not float(stop).is_integer():
        raise MontyError("range wants whole bounds")
    if step == 0 or not float(step).is_integer():
        raise MontyError(f"range wants a whole step other than 0, got {pretty(step)}")
    return [float(i) for i in range(int(start), int(stop), int(step))]


def _fail(message):
    """Stop the program with a message. A library has to be able to say
    why it failed; monty's error model is that saying so ends the run."""
    raise MontyError(str(message))


def _json_of(value):
    """Monty data as Json, the inverse of `as`. A package that builds rows
    hands them back untyped, for the caller to convert at its own door."""
    def plain(v):
        if v is MISSING:
            return None
        if isinstance(v, JsonValue):
            return v.data
        if isinstance(v, Duration):
            return v.seconds
        if isinstance(v, dict):
            return {k: plain(x) for k, x in v.items()}
        if isinstance(v, MontyMap):
            if any(not isinstance(k, str) for k in v.items):
                raise MontyError(f"cannot turn {pretty(v)} into Json", hint="a JSON object's names are strings")
            return {k: plain(x) for k, x in v.items.items()}
        if isinstance(v, (list, tuple, MontySet, Table, Column)):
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
    wait = seconds(timeout, 10.0)
    address = f"{host}:{int(port)}"
    try:
        raw = socketlib.create_connection((str(host), int(port)), timeout=wait)
    except OSError as error:
        raise MontyError(f"could not connect to {address}: {error}") from None
    if tls:
        import ssl  # 4ms of module setup only a TLS connection needs

        try:
            raw = ssl.create_default_context().wrap_socket(raw, server_hostname=str(host))
        except (OSError, ssl.SSLError) as error:
            raise MontyError(f"could not secure the connection to {address}: {error}") from None
    # The timeout stays on the socket, so byte reads fail loudly rather
    # than hang. lines() manages its own idle deadline per recv.
    return Socket(raw, address)


def _serve(port):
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


def each(f, column: Column) -> Column:
    return Column(array("d", map(f, column.data)))


def _round(value, places=None):
    if places is not None:
        digits = places
        if not isinstance(digits, float) or not digits.is_integer():
            raise MontyError(f"round wants a whole number of places, got {pretty(places)}")
        if isinstance(value, D.Dist):
            return D.lift1(lambda v: round(v, int(digits)), value)
        if isinstance(value, Column):
            return lift(round, value, int(digits), None)
        return float(round(value, int(digits)))
    if isinstance(value, D.Dist):
        return D.lift1(round, value)
    if isinstance(value, Column):
        return each(round, value)
    return float(round(value))


def _abs(value):
    if isinstance(value, Column):
        return each(abs, value)
    return D.lift1(abs, value) if isinstance(value, D.Dist) else abs(value)


def _floor(value):
    if isinstance(value, Column):
        return each(math.floor, value)
    return D.lift1(math.floor, value) if isinstance(value, D.Dist) else float(math.floor(value))


def _near(a, b, within=None):
    if isinstance(a, M.Colour) or isinstance(b, M.Colour):
        if not isinstance(a, M.Colour) or not isinstance(b, M.Colour):
            raise MontyError(f"near cannot compare {pretty(a)} and {pretty(b)}")
        return a.distance(b) <= within
    if isinstance(a, M.MImage) or isinstance(b, M.MImage):
        if not isinstance(a, M.MImage) or not isinstance(b, M.MImage):
            raise MontyError(f"near cannot compare {pretty(a)} and {pretty(b)}")
        return a.compare(b, within)["same"]
    if isinstance(a, Duration) != isinstance(b, Duration):
        raise MontyError(f"near cannot compare {pretty(a)} and {pretty(b)}")
    x = seconds(a)
    y = seconds(b)
    tolerance = seconds(within)
    if tolerance is None:
        # One part in a million, with an absolute floor so comparisons
        # against zero do not demand exactness.
        tolerance = max(1e-6 * max(abs(x), abs(y)), 1e-12)
    return abs(x - y) <= tolerance


def _stdin_stream():
    def gen():
        for line in sys.stdin:
            yield line.rstrip("\r\n")

    return Stream("stdin", gen())


def _tail(path):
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
    def gen():
        seen = set()
        while True:
            for path in sorted(globlib.glob(str(pattern))):
                if path not in seen:
                    seen.add(path)
                    yield path
            time.sleep(0.5)

    return Stream(f"watch {pattern}", gen())


def _paint(interp, line, width, height, f):
    """Every pixel from a function of its position, painted into a PNG.
    The function runs once per pixel, so a large canvas is a large loop."""
    w = whole(width, "paint wants a whole width", line)
    h = whole(height, "paint wants a whole height", line)
    if w < 1 or h < 1:
        raise MontyError("paint wants a width and a height of at least 1", line)
    out = bytearray()
    for y in range(h):
        for x in range(w):
            c = interp.call(f, [float(x), float(y)], {}, line)
            if not isinstance(c, M.Colour):
                raise MontyError(f"paint's function returned {pretty(c)} at {x},{y}, not a Colour", line)
            out += bytes((c.r, c.g, c.b, c.a))
    return M.MImage(M.write_png(w, h, bytes(out)))


_paint.wants_interpreter = True


def _rgb(r, g, b, a=255.0):
    return M.Colour(
        M.channel(r, "rgb's red"),
        M.channel(g, "rgb's green"),
        M.channel(b, "rgb's blue"),
        M.channel(a, "rgb's alpha"),
    )


def install_builtins(env: Env):
    def reg(name, fn):
        env.declare(name, Builtin(name, fn))

    def as_display(v) -> str:
        return v if isinstance(v, str) else pretty_block(v)

    reg("print", lambda *a: print(" ".join(as_display(v) for v in a)))
    reg("len", lambda v: float(len(v)))
    reg("Map", MontyMap)
    reg("Set", MontySet)
    reg("Table", make_table)
    reg("Column", make_column)
    reg("fields", lambda r: list(r.columns if isinstance(r, Table) else r))
    reg("fail", _fail)
    reg("json_of", _json_of)
    reg("json_object", _json_object)
    reg("cell", ffi.cell)
    reg("cell_ptr", ffi.cell_ptr)
    reg("cell_str", ffi.cell_str)
    reg("ptr_of", ffi.ptr_of)
    reg("null", ffi.null)
    reg("is_null", ffi.is_null)
    reg("range", _range)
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
    reg("rgb", _rgb)
    reg("colour", M.colour_of_hex)
    reg("paint", _paint)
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
    reg("min", lambda *a: min(a))
    reg("max", lambda *a: max(a))
    reg("abs", _abs)
    reg("round", _round)
    reg("floor", _floor)
    reg("str", lambda v: v if isinstance(v, str) else pretty(v))
    reg("num", lambda v: float(v))
    reg("ord", _ord)
    reg("chr", _chr)


def run_file(path: str):
    with open(path) as f:
        result = Interpreter(path=Path(path)).run(f.read())
    if result is not None:
        print(render(result).text)
    return result
