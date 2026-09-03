"""Static checker. Two jobs in one walk, name resolution (definitions,
uses, unknown names) and bottom-up type synthesis checked against
annotations. Errors accumulate per statement so the LSP can show many."""

from dataclasses import dataclass, field

from . import ast as A
from . import exhaustive as X
from . import ffi
from . import types as T
from .errors import MontyError
from .parser import TYPE_NAMES
from .signatures import by_name
from .types import (
    AUDIO,
    BOOL,
    CLIP,
    COLOUR,
    DUR,
    IMAGE,
    JSONT,
    MISSING,
    NIL,
    NUM,
    REGION,
    STR,
    TRANSCRIPT,
    VIDEO,
    VIEW,
    DistT,
    FnT,
    ListT,
    Media,
    OptT,
    RecordT,
    StreamT,
    Var,
    assignable,
    pretty_type,
    resolve,
)
from .validate import convert
from .values import Duration


@dataclass
class Diag:
    line: int
    col: int
    end: int
    message: str
    hint: str | None = None
    cycle: bool = False  # an import cycle, reported unwrapped by the loader


@dataclass
class Binding:
    type: T.Type
    line: int = 0
    col: int = 0
    end: int = 0


@dataclass
class Occ:
    """One identifier occurrence, for hover and go-to-definition."""

    line: int
    col: int
    end: int
    name: str
    type: T.Type
    def_line: int
    def_col: int
    def_end: int
    kind: str = "value"  # or "type"


@dataclass
class HoleFact:
    """The checker facts retained for one typed hole."""

    node: object
    type: T.Type
    required: T.Type
    scope: dict[str, T.Type]


@dataclass
class CheckResult:
    diags: list = field(default_factory=list)
    occs: list = field(default_factory=list)
    type_names: dict = field(default_factory=dict)  # resolved alias target -> declared name
    node_types: dict = field(default_factory=dict)  # id(AST node) -> inferred type
    holes: list[HoleFact] = field(default_factory=list)
    # Test names are per-program, not per-Checker: a Checker persists across
    # notebook cells and REPL turns, where a repeated name is not a mistake.
    test_names: set = field(default_factory=set)


class CheckAbort(Exception):
    pass


MEDIA_SIM = (IMAGE, REGION, AUDIO, TRANSCRIPT, VIDEO, CLIP)
EVIDENCE_HINT = "if p(d) > 0.9 { } or if (d) @ 0.9 { }"


def _base_media(t: T.Type) -> T.Type:
    return T.SUPERTYPE.get(t, t)


_NO_LITERAL = object()


def _literal_value(node):
    """The value of a literal expression node, or _NO_LITERAL."""
    match node:
        case A.Num(value=value):
            return value
        case A.Str(value=value):
            return value
        case A.Bool(value=value):
            return value
        case A.Dur(seconds=seconds):
            return Duration(seconds)
        case A.Unary(op="-", operand=A.Num(value=value)):
            return -value
    return _NO_LITERAL


PURE_PRED_BUILTINS = {"len", "abs", "round", "floor", "min", "max", "sum", "num", "str", "range"}


def _tyvar_scope(tyvars, bounds) -> dict:
    """The type parameters a declaration brings into scope, each carrying
    whatever bound was written against it."""
    b = dict(bounds)
    return {v: T.TVar(v, b.get(v, "")) for v in tyvars}


class Checker:
    def __init__(self, path=None, loader=None):
        self.path = path  # this file, so `use` resolves relative to it
        self._loader = loader
        self.module: dict[str, Binding] = {}
        self.type_defs: dict[str, T.Type] = {}
        self.type_sites: dict[str, tuple] = {}  # name -> (line, col, end)
        self.module_records: dict = {}  # a module's record type -> its alias

    # public API

    def check_program(self, stmts: list) -> CheckResult:
        self._reset()
        saved = dict(self.module)
        saved_types = dict(self.type_defs)
        saved_sites = dict(self.type_sites)
        self.register(stmts)
        self._reset()
        for stmt in stmts:
            try:
                self.stmt(stmt)
            except CheckAbort:
                pass
        if self.result.diags:
            self.module.clear()
            self.module.update(saved)
            self.type_defs.clear()
            self.type_defs.update(saved_types)
            self.type_sites.clear()
            self.type_sites.update(saved_sites)
        else:
            for name, b in self.module.items():
                self.module[name] = Binding(resolve(b.type, self.subst), b.line, b.col, b.end)
        self.result.node_types = {
            node_id: resolve(t, self.subst) for node_id, t in self.result.node_types.items()
        }
        for hole in self.result.holes:
            hole.type = resolve(hole.type, self.subst)
            hole.required = resolve(hole.required, self.subst)
            hole.scope = {name: resolve(t, self.subst) for name, t in hole.scope.items()}
        self.result.type_names = self.display_names()
        return self.result

    def _reset(self):
        self.result = CheckResult()
        self.subst: dict = {}
        self.scopes: list[dict] = [self.module]
        self.match_depth = 0
        self.fn_stack: list[T.Type] = []
        self.gen_stack: list = []  # yield elem type per fn, None when not a generator
        self.tyvar_scopes: list[dict] = []  # [T] parameter names in the enclosing fns
        self.hooks: list = []  # (kind, body) for before/after, in source order

    #: Statements that introduce a name usable before the line it is on.
    DECLARATIONS = (A.Use, A.TypeDecl, A.NativeType, A.NativeFn, A.Foreign, A.FnDef)

    def register(self, stmts: list):
        """Declare every top-level name before anything is checked, so a
        function may call one defined further down the file and a type may
        name one declared later.

        Twice, because a declaration can depend on another declaration: the
        first round registers what it can, the second sees the rest.
        Diagnostics here are thrown away — the real pass reports them, in
        source order, against fully populated scopes.
        """
        for _ in range(2):
            for stmt in stmts:
                if isinstance(stmt, self.DECLARATIONS):
                    try:
                        self.stmt(stmt)
                    except (CheckAbort, MontyError):
                        pass
            self.subst = {}

    # infrastructure

    def error(self, node, message: str, hint: str | None = None, cycle: bool = False):
        end = node.col + (len(node.ident) if isinstance(node, A.Name) else 1)
        self.result.diags.append(Diag(node.line, node.col, end, message, hint, cycle))
        return Var()

    def fatal(self, node, message: str, hint: str | None = None):
        self.error(node, message, hint)
        raise CheckAbort()

    @property
    def loader(self):
        if self._loader is None:
            from .modules import Loader  # modules checks a package with this checker

            self._loader = Loader()
        return self._loader

    def lookup(self, name: str) -> Binding | None:
        for scope in reversed(self.scopes):
            if name in scope:
                return scope[name]
        return None

    def declare(self, name: str, binding: Binding):
        self.scopes[-1][name] = binding

    def pretty(self, t: T.Type) -> str:
        return pretty_type(t, self.subst, self.display_names())

    def display_names(self) -> dict:
        """Resolved alias targets keyed back to their declared names, so
        messages and hovers say Order, not the expanded record."""
        names: dict = dict(self.module_records)
        for name, target in self.type_defs.items():
            if isinstance(target, T.AliasScheme):
                continue
            try:
                names.setdefault(target, name)
            except TypeError:
                pass
        return names

    def expect(self, node, src: T.Type, dst: T.Type, what: str):
        if self._literal_against(node, resolve(dst, self.subst), what):
            return
        if self._fresh_record_against(node, src, dst, what):
            return
        if not assignable(src, dst, self.subst):
            self.error(node, f"{what} wants {self.pretty(dst)}, got {self.pretty(src)}")

    def _fresh_record_against(self, node, src: T.Type, dst: T.Type, what: str) -> bool:
        """Check a new record field by field without making records covariant.

        Replacing a field on the new outer record cannot change another
        record. Mutable values held inside fields still use their invariant
        container rules.
        """
        rsrc, rdst = resolve(src, self.subst), resolve(dst, self.subst)
        if not isinstance(node, A.RecordLit) or not isinstance(rsrc, RecordT):
            return False
        if not isinstance(rdst, RecordT) or any(name is None for name, _ in node.fields):
            return False
        source_types = dict(rsrc.fields)
        source_nodes = dict(node.fields)
        trial = dict(self.subst)
        for name, wanted in rdst.fields:
            fits = name in source_types and self._fresh_field_fits(
                source_nodes[name], source_types[name], wanted, trial
            )
            if not fits:
                self.error(node, f"{what} wants {self.pretty(rdst)}, got {self.pretty(rsrc)}")
                return True
        self.subst.clear()
        self.subst.update(trial)
        return True

    def _fresh_field_fits(self, node, src: T.Type, dst: T.Type, subst: dict) -> bool:
        resolved = resolve(dst, subst)
        if isinstance(resolved, (T.UnionT, T.LitT, T.RefinedT)):
            value = _literal_value(node)
            if value is not _NO_LITERAL:
                _, issues = convert(value, resolved)
                return not [m for _, m in issues if "could not be evaluated" not in m]
        return assignable(src, dst, subst)

    def json_fits(self, src: T.Type, dst: T.Type) -> bool:
        """Whether an annotation converts Json on its own, so `let r: Repo =
        web.json(url)` needs no `as Repo` after it. The annotation is the only
        place this happens. An argument and a return still want the cast
        written, so a conversion cannot fail out of sight inside a call."""
        if T.widen(resolve(src, self.subst)) != JSONT:
            return False
        return dst != JSONT and not T.contains_tvar(dst)

    def _literal_against(self, node, rdst: T.Type, what: str) -> bool:
        """A literal flowing into a union, literal or refined type is
        checked here, at compile time. Returns True when handled."""
        if not isinstance(rdst, (T.UnionT, T.LitT, T.RefinedT)):
            return False
        value = _literal_value(node)
        if value is _NO_LITERAL:
            return False
        _, issues = convert(value, rdst)
        real = [m for _, m in issues if "could not be evaluated" not in m]
        if real:
            self.error(node, f"{what} wants {self.pretty(rdst)}: {real[0]}")
        return True

    # type annotations

    def resolve_ann(self, t, node):
        """Substitute declared type names, merge &, and check where
        predicates. Every annotation passes through here once."""
        shape = ANNOTATIONS.get(type(t))
        return shape(self, t, node) if shape is not None else t

    def ann_named(self, t, node):
        for scope in reversed(self.tyvar_scopes):
            if t.name in scope:
                return scope[t.name]
        target = self.type_defs.get(t.name)
        if target is None:
            return self.error(node, f"unknown type {t.name!r}", hint=f"type {t.name} = ...")
        if isinstance(target, T.AliasScheme):
            args = ", ".join("num" for _ in target.tyvars)
            return self.error(
                node,
                f"{t.name} wants {len(target.tyvars)} type argument"
                f"{'s' if len(target.tyvars) != 1 else ''}",
                hint=f"{t.name}[{args}]",
            )
        self.type_occ(t.name, t.line, t.col, target)
        return target

    def ann_app(self, t, node):
        target = self.type_defs.get(t.name)
        if target is None:
            return self.error(node, f"unknown type {t.name!r}", hint=f"type {t.name}[T] = ...")
        if not isinstance(target, T.AliasScheme):
            return self.error(node, f"{t.name} is not generic and takes no type arguments")
        if len(t.args) != len(target.tyvars):
            return self.error(
                node,
                f"{t.name} wants {len(target.tyvars)} type arguments, got {len(t.args)}",
            )
        args = tuple(self.resolve_ann(a, node) for a in t.args)
        resolved = T.substitute(target.body, dict(zip(target.tyvars, args)))
        self.type_occ(t.name, t.line, t.col, resolved)
        return resolved

    def ann_and(self, t, node):
        left = self.resolve_ann(t.left, node)
        right = self.resolve_ann(t.right, node)
        if isinstance(left, Var) or isinstance(right, Var):
            return Var()
        try:
            return T.merge_records(left, right)
        except ValueError as error:
            return self.error(node, str(error))

    def ann_refined(self, t, node):
        base = self.resolve_ann(t.base, node)
        self.check_pred(t, base, {}, node)
        return T.RefinedT(base, t.pred) if base is not t.base else t

    def ann_record(self, t, node):
        bases: dict = {}
        preds: dict = {}
        for name, f in t.fields:
            if isinstance(f, T.RefinedT):
                bases[name] = self.resolve_ann(f.base, node)
                preds[name] = f
            else:
                bases[name] = self.resolve_ann(f, node)
        # A predicate can name a sibling field, so every base has to be
        # resolved before any predicate is checked.
        siblings = {n: T.widen(b) for n, b in bases.items()}
        fields = {}
        for name, base in bases.items():
            if name in preds:
                self.check_pred(preds[name], base, siblings, node)
                fields[name] = T.RefinedT(base, preds[name].pred)
            else:
                fields[name] = base
        self._check_defaults(t, fields, node)
        return RecordT(tuple(sorted(fields.items())), t.defaults)

    def _check_defaults(self, t: RecordT, fields: dict, node):
        for name, default in t.defaults:
            ft = fields.get(name)
            if ft is None:
                continue
            _, issues = convert(default, ft)
            real = [m for _, m in issues if "could not be evaluated" not in m]
            if real:
                self.error(node, f"the default for {name!r} does not fit: {real[0]}")

    def check_pred(self, refined: "T.RefinedT", base: T.Type, siblings: dict, node):
        """A where predicate sees `it`, sibling fields and the pure
        builtins, and nothing else."""
        scope = {"it": Binding(T.widen(base))}
        for name, bt in siblings.items():
            if name != "it":
                scope[name] = Binding(bt)
        saved_scopes = self.scopes
        self.scopes = [scope]
        try:
            pt = resolve(self.expr(refined.pred), self.subst)
        finally:
            self.scopes = saved_scopes
        if pt != BOOL and not isinstance(pt, Var):
            self.error(node, f"a where constraint must be a bool, got {self.pretty(pt)}")
        self._pure_pred(refined.pred)

    def _pure_pred(self, pred):
        from dataclasses import fields as dc_fields
        from dataclasses import is_dataclass

        if isinstance(pred, A.Method):
            self.error(pred, "a where constraint cannot call methods; constraints are pure")
            return
        if isinstance(pred, A.Call):
            name = pred.fn.ident if isinstance(pred.fn, A.Name) else "?"
            if name not in PURE_PRED_BUILTINS:
                self.error(pred, f"a where constraint cannot call {name!r}; constraints are pure")
        if not is_dataclass(pred):
            return
        for f in dc_fields(pred):
            value = getattr(pred, f.name)
            for item in value if isinstance(value, list) else [value]:
                if isinstance(item, tuple):
                    for part in item:
                        if isinstance(part, A.Node):
                            self._pure_pred(part)
                elif isinstance(item, A.Node):
                    self._pure_pred(item)

    def type_occ(self, name: str, line: int, col: int, resolved: T.Type):
        if not line:
            return
        d_line, d_col, d_end = self.type_sites.get(name, (line, col, col + len(name)))
        self.result.occs.append(
            Occ(line, col, col + len(name), name, resolved, d_line, d_col, d_end, kind="type")
        )

    def field_occ(self, node, name: str, ft: T.Type):
        """A record field access hovers with its field type."""
        end = node.col + len(name)
        self.result.occs.append(
            Occ(node.line, node.col, end, name, ft, node.line, node.col, end)
        )

    def type_argument(self, node):
        """A Name in argument position that denotes a type, for
        photo.ask(Receipt)."""
        if not isinstance(node, A.Name) or self.lookup(node.ident) is not None:
            return None
        if node.ident in self.type_defs:
            t = self.type_defs[node.ident]
            if isinstance(t, T.AliasScheme):
                return None
            self.type_occ(node.ident, node.line, node.col, t)
            return t
        return TYPE_NAMES.get(node.ident)

    ISSUE = None  # set below, {message: str, path: str}

    def let_pair(self, s, first: str, second: str, value):
        """let value, issues = expr as T. Taking the issues is what stops
        a failed conversion from raising."""
        self.expr(value.expr)
        t = self.resolve_ann(value.type, value)
        if isinstance(t, ListT):
            first_type = t  # the rows that fit, in order
        else:
            first_type = OptT(t) if not isinstance(t, OptT) else t
        pairs = ((first, first_type, s.col), (second, ListT(Checker.ISSUE), s.second_col))
        for name, nt, col in pairs:
            b = Binding(nt, s.line, col, col + len(name))
            self.declare(name, b)
            self.result.occs.append(
                Occ(s.line, col, b.end, name, nt, s.line, col, b.end)
            )

    # statements

    DOC_REF = None  # compiled below, after the method tables

    def check_doc(self, s, doc: str) -> None:
        """Resolve every [name] reference a doc comment makes."""
        import difflib
        import re

        candidates = None
        for m in re.finditer(r"\[([A-Za-z_][\w.]*|@|~|\?\?|&|\|>)\](?!\()", doc):
            name = m.group(1)
            head = name.split(".")[0]
            if self.lookup(head) is not None or head in self.type_defs:
                continue
            if candidates is None:
                candidates = DOC_TARGETS | set(self.type_defs)
                for scope in self.scopes:
                    candidates |= set(scope)
                for param in getattr(s, "params", ()) or ():
                    if param.name:
                        candidates.add(param.name)
                    elif param.pattern is not None:
                        candidates |= set(A.pattern_names(param.pattern))
            if head in candidates:
                continue
            close = difflib.get_close_matches(head, sorted(candidates), n=1)
            self.error(
                s,
                f"doc reference [{name}] is unknown",
                hint=f"[{close[0]}]" if close else "name something in scope",
            )

    def block(self, body: list) -> None:
        """Check a body in a scope of its own."""
        self.scopes.append({})
        for inner in body:
            self.stmt(inner)
        self.scopes.pop()

    def bind_name(self, name: str, t: T.Type, node) -> None:
        """Declare a name, and record the definition it is."""
        end = node.col + len(name)
        self.declare(name, Binding(t, node.line, node.col, end))
        self.result.occs.append(
            Occ(node.line, node.col, end, name, t, node.line, node.col, end)
        )

    def bind_type(self, name: str, t: T.Type, node) -> None:
        end = node.col + len(name)
        self.type_defs[name] = t
        self.type_sites[name] = (node.line, node.col, end)
        self.result.occs.append(
            Occ(node.line, node.col, end, name, t, node.line, node.col, end, kind="type")
        )

    def stmt(self, s):  # noqa: C901 - one arm per statement kind, so the count is the grammar's
        if getattr(s, "doc", None) is not None:
            self.check_doc(s, s.doc)
        match s:
            case A.Let(name=name, value=value, ann=ann):
                self.let_stmt(s, name, value, ann)
            case A.Assign(target=target, value=value):
                self.assign(target, self.expr(value))
            case A.FnDef():
                self.fn_def(s)
            case A.If():
                self.if_stmt(s)
            case A.For(var=var, iterable=iterable, body=body):
                self.for_stmt(s, var, iterable, body)
            case A.Foreign(decls=decls):
                self.foreign_stmt(decls)
            case A.NativeType(name=name):
                self.bind_type(name, T.Opaque(name), s)
            case A.NativeFn(name=name, params=params_ast, ret_ann=ret_ann):
                self.native_fn(s, name, params_ast, ret_ann, s.tyvars, s.bounds)
            case A.Use(path=spec, alias=alias):
                self.use_stmt(s, spec, alias)
            case A.Hook(kind=kind, body=body):
                self.hook_stmt(s, kind, body)
            case A.TestDef(name=name, body=body, var=var, cases=cases):
                self.test_def(s, name, body, var, cases)
            case A.Assert(expr=expr, body=body):
                self.assert_stmt(expr, body)
            case A.Break() | A.Continue():
                pass  # the parser has already refused one outside a loop
            case A.While(cond=cond, body=body):
                self.check_condition(cond, resolve(self.expr(cond), self.subst))
                self.block(body)
            case A.Yield(value=value):
                self.yield_stmt(s, value)
            case A.Return(value=value):
                self.return_stmt(s, value)
            case A.LetPattern(pattern=pattern, value=value):
                self.bind_pattern(pattern, self.expr(value))
            case A.LetPair(first=first, second=second, value=value):
                self.let_pair(s, first, second, value)
            case A.TypeDecl(name=name, type=t, tyvars=tyvars):
                self.type_decl(s, name, t, tyvars)
            case A.ExprStmt(expr=expr):
                self.expr(expr)

    def let_stmt(self, s, name: str, value, ann) -> None:
        if ann is not None:
            ann = self.resolve_ann(ann, s)
            vt = self.expr(value, ann)
            if not self.json_fits(vt, ann):
                self.expect(value, vt, ann, f"let {name}")
            vt = ann
        else:
            vt = self.expr(value)
        self.bind_name(name, vt, s)

    def for_stmt(self, s, var: str, iterable, body: list) -> None:
        elem = self.loop_element(s, self.expr(iterable))
        self.scopes.append({})
        self.bind_loop(s, var, elem)
        for inner in body:
            self.stmt(inner)
        self.scopes.pop()

    def foreign_stmt(self, decls: list) -> None:
        for decl in decls:
            if isinstance(decl, A.ForeignStruct):
                # A C struct is a monty record, and its name is a type so
                # it can be written in annotations.
                spec = ffi.Struct(decl.name, tuple(decl.fields))
                self.bind_type(decl.name, ffi.monty_param(spec), decl)
                continue
            specs = [spec for _, spec in decl.params]
            names = [name for name, _ in decl.params]
            try:
                ffi.check_signature(decl, decl.name, specs, decl.ret)
            except MontyError as error:
                self.error(decl, error.message, error.hint)
                continue
            self.bind_name(
                decl.name, ffi.signature(specs, decl.ret, names if any(names) else ()), decl
            )

    def native_fn(self, s, name, params_ast: list, ret_ann, tyvars, bounds) -> None:
        if tyvars:
            self.tyvar_scopes.append(_tyvar_scope(tyvars, bounds))
        params = []
        for param in params_ast:
            if param.ann is None:
                self.error(s, f"native parameter {param.name!r} needs a type")
                params.append(Var())
            else:
                params.append(self.resolve_ann(param.ann, s))
        names, min_args = self.param_metadata(params_ast, params)
        ret = self.resolve_ann(ret_ann, s) if ret_ann is not None else NIL
        if tyvars:
            self.tyvar_scopes.pop()
        self.bind_name(name, FnT(tuple(params), ret, tyvars, bounds, names, min_args), s)

    def use_stmt(self, s, spec: str, alias: str) -> None:
        from .modules import ImportCycle  # modules checks a package with this checker

        try:
            module = self.loader.check(spec, self.path)
        except MontyError as error:
            self.error(s, error.message, error.hint, cycle=isinstance(error, ImportCycle))
            return
        self.bind_name(alias, module.record, s)
        # A module's types live under their dotted name, so every later
        # stage that understands NamedT understands sqlite.Db.
        site = (s.line, s.col, s.col + len(alias))
        for name, t in module.types.items():
            self.type_defs[f"{alias}.{name}"] = t
            self.type_sites[f"{alias}.{name}"] = site
        # So diagnostics and hovers say `mathx`, not its whole record.
        self.module_records[module.record] = alias

    def hook_stmt(self, s, kind: str, body: list) -> None:
        if self.result.test_names:
            self.error(
                s,
                f"{kind!r} must come before the tests it wraps",
                hint="move it above the first test in the file",
            )
        self.hooks.append((kind, body))

    def run_hooks(self, want: str) -> None:
        for kind, body in self.hooks:
            if kind == want:
                for inner in body:
                    self.stmt(inner)

    def test_def(self, s, name: str, body: list, var: str, cases) -> None:
        if name in self.result.test_names:
            self.error(s, f"duplicate test name {name!r}")
        self.result.test_names.add(name)
        self.scopes.append({})
        if cases is not None:
            self.bind_loop(s, var, self.loop_element(s, self.expr(cases)))
        # before/after share the test's scope, so a value the setup
        # declares is visible to the body and to the teardown.
        self.run_hooks("before")
        for inner in body:
            self.stmt(inner)
        self.run_hooks("after")
        self.scopes.pop()

    def assert_stmt(self, expr, body) -> None:
        if body is not None:
            self.block(body)
            return
        # check_condition gives the distribution and evidence diagnostics
        # for free, with their @ fix-its.
        self.check_condition(expr, resolve(self.expr(expr), self.subst))

    def yield_stmt(self, s, value) -> None:
        if self.match_depth:
            self.expr(value)
            self.error(s, "yield inside a match arm cannot suspend, use if")
            return
        if not self.gen_stack or self.gen_stack[-1] is None:
            self.expr(value)
            self.error(
                s, "yield outside a function makes no stream",
                hint="fn firsts(xs: str[]) { for x in xs { yield x[0] } }",
            )
            return
        self.expect(value, self.expr(value, self.gen_stack[-1]), self.gen_stack[-1], "yield")

    def return_stmt(self, s, value) -> None:
        if not self.fn_stack:
            self.error(s, "return outside a function")
            return
        generator = bool(self.gen_stack) and self.gen_stack[-1] is not None
        if generator:
            if value is not None:
                self.error(
                    s, "a generator ends with a bare return; yield its values instead"
                )
            return
        rt = NIL if value is None else self.expr(value, self.fn_stack[-1])
        if not assignable(rt, self.fn_stack[-1], self.subst):
            self.error(
                s,
                f"return type mismatch, this function returns "
                f"{self.pretty(self.fn_stack[-1])}, got {self.pretty(rt)}",
            )

    def type_decl(self, s, name: str, t, tyvars: list) -> None:
        # The site is recorded before the body resolves, so a name inside
        # the body that reaches this declaration points back at it.
        self.type_sites[name] = (s.line, s.col, s.col + len(name))
        if tyvars:
            self.tyvar_scopes.append({v: T.TVar(v) for v in tyvars})
            body = self.resolve_ann(t, s)
            self.tyvar_scopes.pop()
            self.bind_type(name, T.AliasScheme(tyvars, body), s)
        else:
            self.bind_type(name, self.resolve_ann(t, s), s)

    def loop_element(self, node, iterable_type: T.Type) -> T.Type:
        """The element type of something a `for` or a test's cases iterate."""
        it = T.widen(resolve(iterable_type, self.subst))
        if isinstance(it, (ListT, StreamT, T.SetT)):
            return it.elem
        if isinstance(it, T.MapT):
            return it.key
        if it == STR:
            return STR
        if isinstance(it, Var):
            return Var()
        return self.error(node, f"cannot loop over {self.pretty(it)}")

    def bind_loop(self, node, var: str, elem: T.Type):
        """Bind a loop or test-case variable, by name or by pattern, into
        the scope the caller has already pushed."""
        if node.pattern is not None:
            self.bind_pattern(node.pattern, elem)
            return
        col = node.var_col
        b = Binding(elem, node.line, col, col + len(var))
        self.declare(var, b)
        self.result.occs.append(
            Occ(node.line, col, b.end, var, elem, node.line, col, b.end)
        )

    def fn_def(self, s: A.FnDef):
        if s.tyvars:
            self.tyvar_scopes.append(_tyvar_scope(s.tyvars, s.bounds))
        params = []
        for p in s.params:
            if p.ann is None:
                self.error(
                    s,
                    f"parameter {p.name!r} of {s.name!r} needs a type annotation",
                    hint=f"fn {s.name}({p.name}: num, ...)",
                )
                params.append(Var())
            else:
                params.append(self.resolve_ann(p.ann, s))
        names, min_args = self.param_metadata(s.params, params)
        ret = self.resolve_ann(s.ret_ann, s) if s.ret_ann is not None else Var()
        elem = self.generator_elem(s, s.body, s.ret_ann, ret)
        if elem is not None:
            ret = StreamT(elem)
        fn_type = FnT(tuple(params), ret, s.tyvars, s.bounds, names, min_args)
        b = Binding(fn_type, s.line, s.col, s.col + len(s.name))
        self.declare(s.name, b)
        self.result.occs.append(
            Occ(s.line, s.col, b.end, s.name, fn_type, s.line, s.col, b.end)
        )
        self.scopes.append({})
        self.bind_params(s.params, params)
        self.fn_stack.append(ret)
        self.gen_stack.append(elem)
        for inner in s.body:
            self.stmt(inner)
        self.gen_stack.pop()
        self.fn_stack.pop()
        self.scopes.pop()
        resolved_ret = resolve(ret, self.subst)
        if (
            elem is None
            and not isinstance(resolved_ret, Var)
            and resolved_ret != NIL
            and not self.leaves(s.body)
        ):
            self.error(
                s,
                f"function {s.name!r} can finish without returning {self.pretty(resolved_ret)}",
            )
        if s.tyvars:
            self.tyvar_scopes.pop()
        if isinstance(ret, Var) and ret.id not in self.subst:
            self.subst[ret.id] = NIL

    def param_metadata(self, params_ast, resolved) -> tuple:
        """Names and the required-argument count, and the defaults are
        checked against their annotations in the defining scope."""
        names = []
        min_args = None
        for i, p in enumerate(params_ast):
            names.append(p.name if p.pattern is None else "")
            if p.default is not None:
                if min_args is None:
                    min_args = i
                self.expect(
                    p.default, self.expr(p.default), resolved[i],
                    f"the default for {p.name!r}",
                )
        return tuple(names), min_args

    def bind_params(self, params_ast, resolved):
        for p, pt in zip(params_ast, resolved):
            if p.pattern is not None:
                self.bind_pattern(p.pattern, pt)
                continue
            pb = Binding(pt, p.line, p.col, p.col + len(p.name))
            self.declare(p.name, pb)
            self.result.occs.append(
                Occ(p.line, p.col, pb.end, p.name, pt, p.line, p.col, pb.end)
            )

    def bind_pattern(self, pat, vt: T.Type, refutable=False, narrowed=frozenset()):
        """Declare every name a destructuring pattern binds."""
        vt = resolve(vt, self.subst)
        match pat:
            case A.PWild():
                return
            case A.PMissing():
                if not isinstance(vt, (OptT, Var)) and vt != MISSING:
                    self.error(pat, f"{self.pretty(vt)} can never be missing")
            case A.PLit(value=value, kind=kind):
                self.pattern_lit(pat, vt, value, kind)
            case A.POr(options=options):
                self.pattern_or(pat, vt, options, refutable, narrowed)
            case A.PBind(name=name):
                b = Binding(vt, pat.line, pat.col, pat.col + len(name))
                self.declare(name, b)
                self.result.occs.append(
                    Occ(pat.line, pat.col, b.end, name, vt, pat.line, pat.col, b.end)
                )
            case A.PRecord(fields=fields, rest=rest):
                self.pattern_record(pat, vt, fields, rest, refutable, narrowed)
            case A.PList(items=items, rest=rest):
                self.pattern_list(pat, vt, items, rest, refutable, narrowed)
            case A.PTuple(items=items):
                self.pattern_tuple(pat, vt, items, refutable, narrowed)

    def subject(self, vt: T.Type, refutable: bool) -> T.Type:
        """What a record or list pattern is matched against. A refutable
        pattern may sit beside a missing arm, so it sees through the
        option; an irrefutable one has to cover every value."""
        wt = T.widen(vt)
        if refutable and isinstance(wt, OptT):
            return T.widen(resolve(wt.inner, self.subst))
        return wt

    def pattern_lit(self, pat, vt: T.Type, value, kind: str) -> None:
        base = vt.inner if isinstance(vt, OptT) else vt
        while isinstance(base, T.RefinedT):
            base = base.base
        if isinstance(base, T.LitT):
            allowed = [base.value]
        elif isinstance(base, T.UnionT):
            allowed = [member.value for member in base.members]
        else:
            wanted = {"num": NUM, "str": STR, "bool": BOOL, "dur": DUR}[kind]
            if not isinstance(base, Var) and base != wanted:
                self.error(pat, f"a {kind} literal can never match {self.pretty(vt)}")
            return
        if value not in allowed:
            self.error(pat, f"{X._lit_source(value)} can never match {self.pretty(vt)}")

    def pattern_or(self, pat, vt: T.Type, options: list, refutable, narrowed) -> None:
        bound: list[dict] = []
        for option in options:
            self.scopes.append({})
            self.bind_pattern(option, vt, refutable, narrowed)
            bound.append(self.scopes.pop())
        names = set(bound[0])
        for other in bound[1:]:
            if set(other) != names:
                self.error(pat, "every side of an or pattern must bind the same names")
                break
        for name, binding in bound[0].items():
            self.declare(name, binding)

    def pattern_record(self, pat, vt, fields: list, rest, refutable, narrowed) -> None:
        wt = self.subject(vt, refutable)
        if not isinstance(wt, RecordT):
            if not isinstance(wt, Var):
                self.error(pat, f"cannot destructure {self.pretty(vt)} as a record")
            for _, sub in fields:
                self.bind_pattern(sub, Var(), refutable, narrowed)
            if rest is not None:
                self.bind_pattern(rest, Var())
            return
        available = dict(wt.fields)
        for fname, sub in fields:
            ft = available.pop(fname, None)
            if ft is None:
                self.error(pat, f"record has no field {fname!r}")
                self.bind_pattern(sub, Var(), refutable, narrowed)
                continue
            ft = resolve(ft, self.subst)
            if fname in narrowed and isinstance(ft, OptT):
                # An earlier arm took the missing case for this field.
                ft = ft.inner
            self.bind_pattern(sub, ft, refutable, narrowed)
        if rest is not None:
            self.bind_pattern(rest, T.record(available))

    def pattern_list(self, pat, vt, items: list, rest, refutable, narrowed) -> None:
        wt = self.subject(vt, refutable)
        if isinstance(wt, ListT):
            elem = wt.elem
        else:
            if not isinstance(wt, Var):
                self.error(pat, f"cannot destructure {self.pretty(vt)} as a list")
            elem = Var()
        for sub in items:
            self.bind_pattern(sub, elem, refutable, narrowed)
        if rest is not None:
            self.bind_pattern(rest, ListT(elem))

    def pattern_tuple(self, pat, vt, items: list, refutable, narrowed) -> None:
        wt = self.subject(vt, refutable)
        if isinstance(wt, T.TupleT) and len(wt.parts) != len(items):
            return self.error(
                pat,
                f"{self.pretty(vt)} has {len(wt.parts)} positions and the pattern names {len(items)}",
            )
        if isinstance(wt, T.TupleT):
            parts = wt.parts
        else:
            if not isinstance(wt, Var):
                self.error(pat, f"cannot destructure {self.pretty(vt)} as a tuple")
            parts = [Var() for _ in items]
        for sub, part in zip(items, parts):
            self.bind_pattern(sub, part, refutable, narrowed)

    def generator_elem(self, node, body, ret_ann, ret):
        """The yield type when this body is a generator, else None."""
        if not A.has_yield(body):
            return None
        if ret_ann is None:
            return Var()
        if isinstance(ret, StreamT):
            return ret.elem
        self.error(
            node,
            f"a generator returns Stream[T], not {self.pretty(ret)}",
            hint="fn firsts(xs: str[]) -> Stream[str] { ... yield x }",
        )
        return Var()

    def fn_expr(self, node, params_ast, body, ret_ann) -> T.Type:
        params = []
        for p in params_ast:
            if p.ann is None:
                self.error(
                    node,
                    f"parameter {p.name!r} of an anonymous fn needs a type annotation",
                    hint="fn(x: num) { return x * 2 }",
                )
                params.append(Var())
            else:
                params.append(self.resolve_ann(p.ann, node))
        names, min_args = self.param_metadata(params_ast, params)
        ret = self.resolve_ann(ret_ann, node) if ret_ann is not None else Var()
        elem = self.generator_elem(node, body, ret_ann, ret)
        if elem is not None:
            ret = StreamT(elem)
        self.scopes.append({})
        self.bind_params(params_ast, params)
        self.fn_stack.append(ret)
        self.gen_stack.append(elem)
        for inner in body:
            self.stmt(inner)
        self.gen_stack.pop()
        self.fn_stack.pop()
        self.scopes.pop()
        resolved_ret = resolve(ret, self.subst)
        if (
            elem is None
            and not isinstance(resolved_ret, Var)
            and resolved_ret != NIL
            and not self.leaves(body)
        ):
            self.error(
                node,
                f"function can finish without returning {self.pretty(resolved_ret)}",
            )
        if isinstance(ret, Var) and ret.id not in self.subst:
            self.subst[ret.id] = NIL
        return FnT(tuple(params), ret, (), (), names, min_args)

    def leaves(self, block: list) -> bool:
        """Whether a block always departs by its last statement. `fail` counts
        because it never returns, so the code after it is unreachable."""
        if not block:
            return False
        match block[-1]:
            case A.Return() | A.Break() | A.Continue():
                return True
            case A.ExprStmt(expr=A.Call(fn=A.Name(ident="fail"))):
                return self.lookup("fail") is None
            case A.If(then=then, other=other):
                return other is not None and self.leaves(then) and self.leaves(other)
            case A.ExprStmt(expr=A.Match(arms=arms)):
                return all(
                    arm.guard is None
                    and isinstance(arm.body, list)
                    and self.leaves(arm.body)
                    for arm in arms
                )
        return False

    def if_stmt(self, s: A.If):
        ct = resolve(self.expr(s.cond), self.subst)
        self.check_condition(s.cond, ct)
        narrowed = self.narrowing(s.cond)
        then_leaves = self.leaves(s.then)
        other_leaves = s.other is not None and self.leaves(s.other)
        self.scopes.append(dict(narrowed.get("then", {})))
        for inner in s.then:
            self.stmt(inner)
        self.scopes.pop()
        if s.other is not None:
            self.scopes.append(dict(narrowed.get("else", {})))
            for inner in s.other:
                self.stmt(inner)
            self.scopes.pop()
        # A branch that always departs takes its own narrowing with it, so
        # everything after the if runs under the other branch's alone.
        survivor = "else" if then_leaves and not other_leaves else "then"
        if self.scopes and then_leaves != other_leaves:
            self.scopes[-1].update(narrowed.get(survivor, {}))

    def match_expr(self, node: A.Match, expected=None) -> T.Type:
        st = resolve(self.expr(node.subject), self.subst)
        wst = T.widen(st)
        if isinstance(wst, DistT):
            return self.error(
                node,
                f"match on a distribution ({self.pretty(st)}) needs a confidence level first",
                hint="match (d > 3) @ 0.9 { true => ... }",
            )
        if wst in (REGION, CLIP):
            return self.error(
                node,
                "match on perceptual evidence needs a confidence level first",
                hint="match r @ 0.8 { true => ... }",
            )
        self.match_depth += 1
        arm_types = []
        narrowed: set[str] = set()
        missing_taken = False
        patterns_ok = True
        for arm in node.arms:
            arm_subject = resolve(st, self.subst)
            if missing_taken and isinstance(arm_subject, OptT):
                # An earlier arm took the missing case for the subject.
                arm_subject = arm_subject.inner
            before = len(self.result.diags)
            arm_types.append(self.arm_type(arm, arm_subject, narrowed, expected))
            patterns_ok = patterns_ok and len(self.result.diags) == before
            # A guarded arm may decline the value, so it narrows nothing.
            if arm.guard is None:
                missing_taken = missing_taken or isinstance(arm.pattern, A.PMissing)
                narrowed |= self.narrowed_fields(arm.pattern)
        self.match_depth -= 1
        result = self.arms_agree(node, arm_types)
        if patterns_ok and not isinstance(resolve(st, self.subst), Var):
            self.check_coverage(node, st)
        return resolve(result, self.subst)

    def branch_type(self, node, narrowed: dict, expected=None) -> T.Type:
        self.scopes.append(dict(narrowed))
        try:
            return resolve(self.expr(node, expected), self.subst)
        finally:
            self.scopes.pop()

    def if_expr(self, node: A.IfExpr, expected=None) -> T.Type:
        self.check_condition(node.cond, resolve(self.expr(node.cond), self.subst))
        narrowed = self.narrowing(node.cond)
        then = self.branch_type(node.then, narrowed.get("then", {}), expected)
        other = self.branch_type(node.other, narrowed.get("else", {}), expected)
        if assignable(other, then, self.subst):
            return resolve(then, self.subst)
        if assignable(then, other, self.subst):
            return resolve(other, self.subst)
        return self.error(
            node,
            f"the branches of if disagree: {self.pretty(then)} and {self.pretty(other)}",
        )

    def arm_type(self, arm, subject: T.Type, narrowed: set, expected=None) -> T.Type:
        """The type an arm's body has, in a scope holding its bindings."""
        self.scopes.append({})
        self.bind_pattern(
            arm.pattern, subject, refutable=True, narrowed=frozenset(narrowed)
        )
        if arm.guard is not None:
            self.check_condition(arm.guard, resolve(self.expr(arm.guard), self.subst))
        if isinstance(arm.body, list):
            at = self.arm_block(arm.body, expected)
        else:
            at = resolve(self.expr(arm.body, expected), self.subst)
        self.scopes.pop()
        return at

    def arm_block(self, body: list, expected=None) -> T.Type:
        """A block arm has the type of a trailing expression, and nil
        otherwise."""
        at = NIL
        for index, inner in enumerate(body):
            if index == len(body) - 1 and isinstance(inner, A.ExprStmt):
                at = resolve(self.expr(inner.expr, expected), self.subst)
            else:
                self.stmt(inner)
        return at

    def narrowed_fields(self, pattern) -> set:
        """The fields an arm takes the missing case for, which a later arm
        may then read as present."""
        if not isinstance(pattern, A.PRecord):
            return set()
        return {name for name, sub in pattern.fields if isinstance(sub, A.PMissing)}

    def arms_agree(self, node, arm_types: list) -> T.Type:
        # A nil arm makes the whole match a statement; values are discarded.
        if any(at == NIL for at in arm_types):
            return NIL
        result = Var()
        for arm, at in zip(node.arms, arm_types):
            if not assignable(at, result, self.subst) and not assignable(
                result, at, self.subst
            ):
                self.error(
                    arm,
                    f"match arms disagree: {self.pretty(result)} and {self.pretty(at)}",
                )
        return result

    def check_coverage(self, node, st: T.Type) -> None:
        witness, unreachable = X.check_match(st, node.arms, self.subst)
        if witness is not None:
            message = (
                "match does not cover every case"
                if witness == "_"
                else f"match does not cover {witness}"
            )
            self.error(node, message, hint="add an arm, or end with _ => ...")
        for index in unreachable:
            self.error(node.arms[index], "this arm is unreachable, earlier arms cover it")

    def check_condition(self, node, ct: T.Type):
        ct = T.widen(ct)
        if ct == BOOL or isinstance(ct, Var):
            return
        if isinstance(ct, DistT):
            self.error(
                node,
                f"branching on a distribution ({self.pretty(ct)}) without a confidence level",
                hint=EVIDENCE_HINT,
            )
        elif ct in (REGION, CLIP):
            self.error(
                node,
                "branching on perceptual evidence without a confidence level",
                hint="if r @ 0.8 { }",
            )
        else:
            self.error(node, f"condition must be a bool, got {self.pretty(ct)}")

    def narrowing(self, cond) -> dict:
        """`x == missing` and `x != missing` narrow x's Optional in the branches."""
        if not isinstance(cond, A.Binary) or cond.op not in ("==", "!="):
            return {}
        name_node = None
        if isinstance(cond.left, A.Name) and isinstance(cond.right, A.Missing):
            name_node = cond.left
        elif isinstance(cond.right, A.Name) and isinstance(cond.left, A.Missing):
            name_node = cond.right
        if name_node is None:
            return {}
        b = self.lookup(name_node.ident)
        if b is None:
            return {}
        bt = resolve(b.type, self.subst)
        if not isinstance(bt, OptT):
            return {}
        is_missing = Binding(MISSING, b.line, b.col, b.end)
        is_present = Binding(bt.inner, b.line, b.col, b.end)
        if cond.op == "==":
            return {"then": {name_node.ident: is_missing}, "else": {name_node.ident: is_present}}
        return {"then": {name_node.ident: is_present}, "else": {name_node.ident: is_missing}}

    def assign(self, target, vt: T.Type):
        match target:
            case A.Name(ident=ident):
                b = self.lookup(ident)
                if b is None:
                    self.error(target, f"unknown name {ident!r}", hint=f"let {ident} = ...")
                    return
                self.expect(target, vt, b.type, ident)
                self.result.occs.append(
                    Occ(target.line, target.col, target.col + len(ident), ident,
                        b.type, b.line, b.col, b.end)
                )
            case A.Index(obj=obj, index=index):
                ot = resolve(self.expr(obj), self.subst)
                if isinstance(ot, ListT):
                    self.expect(index, self.expr(index), NUM, "list index")
                    self.expect(target, vt, ot.elem, "list element")
                elif isinstance(ot, T.MapT):
                    self.map_key(target, ot, index)
                    self.expect(target, vt, ot.value, "map value")
                elif isinstance(ot, RecordT):
                    self.record_key_assign(ot, index, vt, target)
                else:
                    self.error(target, f"cannot assign into {self.pretty(ot)}")
            case A.Attr(obj=obj, name=name):
                ot = T.widen(resolve(self.expr(obj), self.subst))
                if ot in self.module_records:
                    self.error(
                        target,
                        f"cannot assign into the module {self.module_records[ot]!r}",
                    )
                elif ot == JSONT:
                    self.error(
                        target, "Json has no fields until it is converted",
                        hint="raw as Receipt, or let value, issues = raw as Receipt",
                    )
                elif isinstance(ot, RecordT):
                    ft = dict(ot.fields).get(name)
                    if ft is None:
                        self.error(target, f"record has no field {name!r}")
                    else:
                        self.expect(target, vt, ft, name)
                else:
                    self.error(target, f"cannot assign into {self.pretty(ot)}")

    def record_key_assign(self, ot: RecordT, index, vt, target):
        if not isinstance(index, A.Str):
            self.error(index, "record keys must be string literals")
            return
        ft = dict(ot.fields).get(index.value)
        if ft is None:
            self.error(target, f"record has no field {index.value!r}")
        else:
            self.expect(target, vt, ft, index.value)

    # expressions

    def expr(self, node, expected: T.Type | None = None) -> T.Type:
        if expected is not None and not A.has_hole(node):
            expected = None
        t = self._expr(node, expected)
        self.result.node_types[id(node)] = t
        return t

    def _expr(self, node, expected=None) -> T.Type:  # noqa: C901 - one arm per expression kind
        match node:
            case A.Num():
                return NUM
            case A.Dur():
                return DUR
            case A.Str():
                return STR
            case A.Bool():
                return BOOL
            case A.Missing():
                # Polymorphic: `let x = missing` then `x = 3` infers num?,
                # and a list of missing and values infers T?[].
                return OptT(Var())
            case A.Hole():
                required = expected if expected is not None else Var()
                scope = {}
                for bindings in self.scopes:
                    scope.update({name: binding.type for name, binding in bindings.items()})
                self.result.holes.append(HoleFact(node, required, required, scope))
                return required
            case A.FString(parts=parts):
                for kind, part in parts:
                    if kind == "expr":
                        self.expr(part)
                return STR
            case A.FnExpr(params=params, body=body, ret_ann=ret_ann):
                return self.fn_expr(node, params, body, ret_ann)
            case A.Name(ident=ident):
                return self.name_expr(node, ident)
            case A.ListLit(items=items):
                elem = expected.elem if isinstance(expected, ListT) else None
                return self.list_expr(items, elem)
            case A.TupleLit(items=items):
                wanted = expected.parts if isinstance(expected, T.TupleT) else ()
                return T.TupleT(tuple(
                    resolve(self.expr(item, wanted[i] if i < len(wanted) else None), self.subst)
                    for i, item in enumerate(items)
                ))
            case A.RecordLit(fields=fields):
                return self.record_expr(fields, expected)
            case A.Unary(op=op, operand=operand):
                return self.unary(node, op, T.widen(resolve(self.expr(operand), self.subst)))
            case A.Near(left=left, right=right, within=within):
                return self.near_op(node, left, right, within)
            case A.Binary(op=op, left=left, right=right):
                if isinstance(left, A.Hole):
                    rt = resolve(self.expr(right), self.subst)
                    lt = resolve(self.expr(left, self.binary_operand_type(op, rt, expected)), self.subst)
                else:
                    lt = resolve(self.expr(left), self.subst)
                    rt = resolve(
                        self.expr(right, self.binary_operand_type(op, lt, expected)), self.subst
                    )
                return self.binary(node, op, lt, rt)
            case A.Call(fn=fn, args=args, named=named):
                return self.call(node, fn, args, named)
            case A.Method(obj=obj, name=name, args=args, named=named):
                return self.method(node, obj, name, args, named)
            case A.Sift(expr=inner, type=ann):
                return self.sift_expr(node, inner, ann)
            case A.Match():
                return self.match_expr(node, expected)
            case A.IfExpr():
                return self.if_expr(node, expected)
            case A.As(expr=inner, type=ann, optional=optional):
                return self.as_expr(node, inner, ann, optional)
            case A.Attr(obj=obj, name=name):
                return self.attr_expr(node, obj, name)
            case A.Index(obj=obj, index=index):
                return self.index(node, obj, index)
            case A.Pick(obj=obj, x=x, y=y):
                return self.pick(node, obj, x, y)
            case A.Slice(obj=obj, start=start, stop=stop):
                return self.slice(node, obj, start, stop)
        return self.error(node, f"cannot type {type(node).__name__}")

    def name_expr(self, node, ident: str) -> T.Type:
        b = self.lookup(ident)
        if b is not None:
            self.result.occs.append(
                Occ(node.line, node.col, node.col + len(ident), ident,
                    b.type, b.line, b.col, b.end)
            )
            return T.instantiate(resolve(b.type, self.subst))
        if ident in BUILTIN_DOCS:
            return Var()
        return self.error(node, f"unknown name {ident!r}")

    def binary_operand_type(self, op: str, peer: T.Type, expected) -> T.Type | None:
        if op in ("and", "or"):
            return BOOL
        if op == "@":
            return NUM
        if op in ("+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "near"):
            return peer if not isinstance(peer, Var) else expected
        if op == "??":
            return expected
        return None

    def list_expr(self, items: list, expected: T.Type | None = None) -> T.Type:
        elem = expected or Var()
        for item in items:
            it = self.expr(item, elem)
            if not assignable(it, elem, self.subst):
                self.error(
                    item,
                    f"list elements must share a type, got {self.pretty(it)} "
                    f"in a list[{self.pretty(elem)}]",
                )
        return ListT(elem)

    def record_expr(self, fields: list, expected=None) -> T.Type:
        out = {}
        wanted = dict(expected.fields) if isinstance(expected, RecordT) else {}
        for name, v in fields:
            vt = resolve(self.expr(v, wanted.get(name)), self.subst)
            if name is not None:
                out[name] = vt
                continue
            wt = T.widen(vt)
            if isinstance(wt, RecordT):
                out.update(dict(wt.fields))
            elif not isinstance(wt, Var):
                self.error(
                    v, f"can only spread a record, got {self.pretty(vt)}",
                    hint="{...receipt, seen: 3s}",
                )
        return T.record(out)

    def sift_expr(self, node, inner, ann) -> T.Type:
        st = resolve(self.expr(inner), self.subst)
        t = self.resolve_ann(ann, node)
        wt = T.widen(st)
        if wt != JSONT and not isinstance(wt, (ListT, Var)):
            return self.error(
                node, f"@ with a type sifts Json or a list, got {self.pretty(st)}"
            )
        return t

    def as_expr(self, node, inner, ann, optional: bool) -> T.Type:
        self.expr(inner)
        t = self.resolve_ann(ann, node)
        if isinstance(t, Var):
            return t
        if T.contains_tvar(t):
            return self.error(
                node,
                "cannot convert to a type parameter; conversion needs a concrete type",
            )
        if optional and not isinstance(t, OptT):
            return OptT(t)
        return t

    def attr_expr(self, node, obj, name: str) -> T.Type:
        ot = T.widen(resolve(self.expr(obj), self.subst))
        if ot == JSONT:
            return self.error(
                node, "Json has no fields until it is converted",
                hint="raw as Receipt, or let value, issues = raw as Receipt",
            )
        if isinstance(ot, RecordT):
            ft = dict(ot.fields).get(name)
            if ft is None:
                return self.error(node, f"record has no field {name!r}")
            self.field_occ(node, name, ft)
            # A generic reached through a module namespace needs the same
            # fresh instantiation a bare name gets.
            return T.instantiate(resolve(ft, self.subst))
        if isinstance(ot, Var):
            return Var()
        at = OPAQUE_ATTRS.get((ot, name))
        if at is not None:
            self.field_occ(node, name, at)
            return at
        if ot == REGION and name in ("box", "label", "conf", "evidence"):
            return self.error(
                node,
                f"a detection's {name} is not open yet,"
                " docs/proposals/spatial.md has the plan",
                hint="r.x, r.y, r.width and r.height are open",
            )
        return self.error(node, f"{self.pretty(ot)} has no field {name!r}")

    def unary(self, node, op: str, vt: T.Type) -> T.Type:
        if op == "-":
            if vt == NUM or vt == DistT(NUM) or isinstance(vt, Var):
                return vt if not isinstance(vt, Var) else NUM
            return self.error(node, f"cannot negate {self.pretty(vt)}")
        if op == "~":
            if T.widen(vt) == NUM or isinstance(vt, Var):
                return NUM
            return self.error(node, f"~ flips the bits of a number, got {self.pretty(vt)}")
        if vt == BOOL or isinstance(vt, Var):
            return BOOL
        if vt == DistT(BOOL):
            return DistT(BOOL)
        return self.error(node, f"'not' wants a bool, got {self.pretty(vt)}")

    def binary(self, node, op: str, lt: T.Type, rt: T.Type) -> T.Type:
        if isinstance(lt, Var) or isinstance(rt, Var):
            return Var()
        if op == "??":
            return self.coalesce_t(node, lt, rt)
        lt, rt = T.widen(lt), T.widen(rt)
        if op == "@":
            return self.at_op(node, lt, rt)
        if op == "|":
            return self.bitwise(node, op, lt, rt) if lt == NUM else self.condition(node, lt, rt)
        if op in ("&", "^", "<<", ">>"):
            return self.bitwise(node, op, lt, rt)
        if op == "~":
            return self.similarity(node, lt, rt)
        if op == "in":
            return self.contains(node, lt, rt)
        if op in ("and", "or"):
            if DistT(BOOL) in (lt, rt) and all(side in (BOOL, DistT(BOOL)) for side in (lt, rt)):
                return DistT(BOOL)
            for side in (lt, rt):
                self.check_condition(node, side)
            return BOOL
        if op == "to":
            return self.estimate(node, lt, rt)
        if op in ("+", "-", "*", "/", "%"):
            return self.arith(node, op, lt, rt)
        if op in ("==", "!="):
            return self.equality(node, lt, rt)
        if op in ("<", "<=", ">", ">="):
            return self.ordering(node, lt, rt)
        return self.error(node, f"unknown operator {op!r}")

    def estimate(self, node, lt, rt) -> T.Type:
        if lt == NUM and rt == NUM:
            return DistT(NUM)
        return self.error(
            node,
            f"'to' wants two numbers, got {self.pretty(lt)} and {self.pretty(rt)}",
            hint="10 to 100",
        )

    def near_op(self, node, left, right, within) -> T.Type:
        lt, rt = T.widen(self.expr(left)), T.widen(self.expr(right))
        if isinstance(lt, Var) or isinstance(rt, Var):
            if within is not None:
                self.expr(within)
            return Var()
        lifted = isinstance(lt, DistT) or isinstance(rt, DistT)
        lp = lt.payload if isinstance(lt, DistT) else lt
        rp = rt.payload if isinstance(rt, DistT) else rt
        if lp == STR and rp == STR:
            return self.error(
                node,
                "meaning has no default tolerance, state one against the similarity",
                hint='"cat" ~ "kitten" > 0.8',
            )
        if lp == REGION and rp == REGION:
            return self.error(
                node,
                "near on regions is designed but not built, docs/proposals/spatial.md has the plan",
            )
        if COLOUR in (lp, rp):
            self.expect(left, lp, COLOUR, "near")
            self.expect(right, rp, COLOUR, "near")
            return self.tolerance(node, within, "two colours", 'near colour("#1e1e2e") within 3', lifted)
        if lp in (IMAGE, REGION) or rp in (IMAGE, REGION):
            self.expect(left, lp, IMAGE, "near")
            self.expect(right, rp, IMAGE, "near")
            return self.tolerance(node, within, "two images", "near golden within 2", lifted)
        kind = DUR if (lp == DUR and rp == DUR) else NUM
        self.expect(left, lp, kind, "near")
        self.expect(right, rp, kind, "near")
        if within is not None:
            self.expect(within, self.expr(within), kind, "near's within")
        return DistT(BOOL) if lifted else BOOL

    def tolerance(self, node, within, what: str, hint: str, lifted: bool) -> T.Type:
        """Pixels have no default tolerance. A float's error is a
        mathematical fact and this is not one: anti-aliasing, quantisation
        and a GPU's rounding have no size the language can know."""
        if within is None:
            return self.error(node, f"{what} have no default tolerance, state one", hint=hint)
        self.expect(within, self.expr(within), NUM, "near's within")
        return DistT(BOOL) if lifted else BOOL

    def bitwise(self, node, op: str, lt: T.Type, rt: T.Type) -> T.Type:
        if lt == NUM and rt == NUM:
            return NUM
        # `|` sits below `or` so that `d | d > 3` reads as conditioning, which
        # puts a bitwise or below the comparisons too. Say so, because the
        # grouping is the only thing wrong with the line.
        hint = "bracket it, (a | b) == c" if op == "|" and rt == BOOL else None
        return self.error(
            node, f"cannot {op} {self.pretty(lt)} and {self.pretty(rt)}", hint
        )

    def condition(self, node, lt: T.Type, rt: T.Type) -> T.Type:
        if not isinstance(lt, DistT):
            return self.error(node, f"the left side of | must be a distribution, got {self.pretty(lt)}")
        if rt != DistT(BOOL):
            return self.error(
                node,
                f"the right side of | must be evidence, got {self.pretty(rt)}",
                hint="write a condition such as d > 3 on the right side of |",
            )
        return lt

    def coalesce_t(self, node, lt: T.Type, rt: T.Type) -> T.Type:
        if lt == MISSING:
            return rt
        if not isinstance(lt, OptT):
            return self.error(
                node, f"the left side of ?? can never be missing, it is {self.pretty(lt)}"
            )
        inner = lt.inner
        if rt == MISSING:
            return lt
        if isinstance(rt, OptT):
            if assignable(rt.inner, inner, self.subst):
                return lt
        elif assignable(T.widen(rt), inner, self.subst):
            return inner
        return self.error(
            node, f"?? wants a default of type {self.pretty(inner)}, got {self.pretty(rt)}"
        )

    def arith(self, node, op, lt, rt) -> T.Type:
        def num_dist(t):
            return t == NUM or t == DistT(NUM)

        if num_dist(lt) and num_dist(rt):
            return DistT(NUM) if DistT(NUM) in (lt, rt) else NUM
        if lt == STR and rt == STR and op == "+":
            return STR
        if (
            isinstance(lt, ListT) and isinstance(rt, ListT) and op == "+"
            and (assignable(rt.elem, lt.elem, self.subst) or assignable(lt.elem, rt.elem, self.subst))
        ):
            return lt
        if DUR in (lt, rt):
            allowed = {
                ("+", DUR, DUR): DUR, ("-", DUR, DUR): DUR,
                ("*", DUR, NUM): DUR, ("*", NUM, DUR): DUR,
                ("/", DUR, NUM): DUR, ("/", DUR, DUR): NUM,
            }
            out = allowed.get((op, lt, rt))
            if out is not None:
                return out
        hint = None
        if isinstance(lt, OptT) or isinstance(rt, OptT):
            hint = "give the optional a default first, x ?? 0"
        return self.error(node, f"cannot {op} {self.pretty(lt)} and {self.pretty(rt)}", hint)

    def is_missing(self, t: T.Type) -> bool:
        """The literal `missing`, or an optional nothing has been assigned
        to yet, which is the same thing."""
        t = resolve(t, self.subst)
        if t == MISSING:
            return True
        return isinstance(t, OptT) and isinstance(resolve(t.inner, self.subst), Var)

    def equality(self, node, lt, rt) -> T.Type:
        if isinstance(lt, DistT) or isinstance(rt, DistT):
            lp = lt.payload if isinstance(lt, DistT) else lt
            rp = rt.payload if isinstance(rt, DistT) else rt
            if lp in (MISSING,) or rp in (MISSING,):
                return self.error(node, "cannot compare a distribution with missing")
            if assignable(lp, rp, self.subst) or assignable(rp, lp, self.subst):
                return DistT(BOOL)
            return self.error(node, f"cannot compare {self.pretty(lt)} and {self.pretty(rt)}")
        if self.is_missing(lt) or self.is_missing(rt):
            other = rt if self.is_missing(lt) else lt
            if isinstance(other, OptT) or self.is_missing(other):
                return BOOL
            return self.error(
                node,
                f"{self.pretty(other)} can never be missing",
            )
        if lt in (IMAGE, REGION) and rt in (IMAGE, REGION):
            return self.error(
                node,
                "two images do not compare with ==",
                hint="a near b within 0",
            )
        if assignable(lt, rt, self.subst) or assignable(rt, lt, self.subst):
            return BOOL
        return self.error(node, f"cannot compare {self.pretty(lt)} and {self.pretty(rt)}")

    def ordering(self, node, lt, rt) -> T.Type:
        def num_dist(t):
            return t == NUM or t == DistT(NUM)

        if num_dist(lt) and num_dist(rt):
            return DistT(BOOL) if DistT(NUM) in (lt, rt) else BOOL
        if lt == rt and isinstance(lt, T.TupleT):
            return BOOL if _orderable(lt) else self.error(
                node, f"{self.pretty(lt)} has no order, so it cannot be compared"
            )
        if lt == rt and (lt in (STR, DUR) or isinstance(lt, T.TVar)):
            return BOOL if _orderable(lt) else self.error(
                node, f"{self.pretty(lt)} has no order, so it cannot be compared",
                hint=f"declare it [{self.pretty(lt)}: ord]",
            )
        return self.error(node, f"cannot compare {self.pretty(lt)} and {self.pretty(rt)}")

    def at_op(self, node, lt, rt) -> T.Type:
        if rt != NUM:
            return self.error(node, "the right side of @ must be a number between 0 and 1")
        if lt in (BOOL, REGION, CLIP):
            return BOOL
        if lt == DistT(BOOL):
            return BOOL
        if isinstance(lt, ListT) and lt.elem in (REGION, CLIP):
            return lt
        if isinstance(lt, DistT):
            return self.error(
                node,
                f"@ wants evidence, got {self.pretty(lt)}",
                hint="compare first, (d > 3) @ 0.9",
            )
        return self.error(node, f"@ wants evidence on its left, got {self.pretty(lt)}")

    def similarity(self, node, lt, rt) -> T.Type:
        if lt in MEDIA_SIM and rt == STR:
            return NUM
        if rt in MEDIA_SIM and lt == STR:
            return NUM
        if lt == STR and rt == STR:
            return NUM
        return self.error(node, f"cannot take ~ of {self.pretty(lt)} and {self.pretty(rt)}")

    def contains(self, node, lt, rt) -> T.Type:
        if isinstance(rt, ListT):
            self.expect(node, lt, rt.elem, "'in'")
            return BOOL
        if isinstance(rt, (T.MapT, T.SetT)):
            key = rt.key if isinstance(rt, T.MapT) else rt.elem
            self.expect(node, lt, key, "'in'")
            _keyable(self, node, key, "map key" if isinstance(rt, T.MapT) else "set element")
            return BOOL
        if rt == STR or isinstance(rt, RecordT):
            self.expect(node, lt, STR, "'in'")
            return BOOL
        if rt in (IMAGE, REGION, VIDEO, CLIP):
            self.expect(node, lt, STR, "'in'")
            return DistT(BOOL)
        # Audio and transcript search is an exact word match, a plain bool.
        if rt in (AUDIO, TRANSCRIPT):
            self.expect(node, lt, STR, "'in'")
            return BOOL
        return self.error(node, f"'in' cannot search {self.pretty(rt)}")

    def ann_map(self, t, node) -> T.Type:
        key = self.resolve_ann(t.key, node)
        _keyable(self, node, key, "map key")
        return T.MapT(key, self.resolve_ann(t.value, node))

    def ann_set(self, t, node) -> T.Type:
        elem = self.resolve_ann(t.elem, node)
        _keyable(self, node, elem, "set element")
        return T.SetT(elem)

    def map_key(self, node, ot, index) -> None:
        self.expect(index, self.expr(index), ot.key, "map key")
        _keyable(self, node, ot.key, "map key")

    def index(self, node, obj, index) -> T.Type:
        ot = T.widen(resolve(self.expr(obj), self.subst))
        if ot == JSONT:
            return self.error(
                node, "Json cannot be indexed until it is converted",
                hint="raw as Receipt, or let value, issues = raw as Receipt",
            )
        if isinstance(ot, ListT):
            self.expect(index, self.expr(index), NUM, "list index")
            return ot.elem
        if isinstance(ot, T.MapT):
            self.map_key(node, ot, index)
            return ot.value
        if ot == STR:
            self.expect(index, self.expr(index), NUM, "string index")
            return STR
        if isinstance(ot, T.TupleT):
            # Each position has its own type, so the position has to be on
            # the page. A computed one has no answer to give.
            if not isinstance(index, A.Num) or index.value != int(index.value):
                return self.error(index, "a tuple position must be a whole number written out")
            spot = int(index.value)
            if not 0 <= spot < len(ot.parts):
                return self.error(
                    index, f"{self.pretty(ot)} has no position {spot}"
                )
            return ot.parts[spot]
        if isinstance(ot, RecordT):
            if not isinstance(index, A.Str):
                return self.error(index, "record keys must be string literals")
            ft = dict(ot.fields).get(index.value)
            if ft is None:
                return self.error(node, f"record has no field {index.value!r}")
            return ft
        if ot in (IMAGE, REGION):
            self.expect(index, self.expr(index), REGION, "image index")
            return IMAGE
        if isinstance(ot, Var):
            return Var()
        return self.error(node, f"cannot index {self.pretty(ot)}")

    def pick(self, node, obj, x, y) -> T.Type:
        """The shape rule. Each axis is an index or a slice, and an index
        drops that axis, so two indexes give a Colour, one gives a row or a
        column, and none gives a view."""
        ot = T.widen(resolve(self.expr(obj), self.subst))
        spans = 0
        for axis in (x, y):
            if isinstance(axis, A.Span):
                spans += 1
                for bound in (axis.start, axis.stop):
                    if bound is not None:
                        self.expect(bound, self.expr(bound), NUM, "a pixel bound")
            else:
                self.expect(axis, self.expr(axis), NUM, "a pixel coordinate")
        if isinstance(ot, Var):
            return Var()
        if ot not in (IMAGE, REGION):
            return self.error(
                node,
                f"cannot read pixels out of {self.pretty(ot)}",
                hint="two keys read an image, like img[x, y]",
            )
        if spans == 0:
            return COLOUR
        return ListT(COLOUR) if spans == 1 else IMAGE

    def slice(self, node, obj, start, stop) -> T.Type:
        ot = T.widen(resolve(self.expr(obj), self.subst))
        if isinstance(ot, ListT) or ot == STR:
            for bound in (start, stop):
                if bound is not None:
                    self.expect(bound, self.expr(bound), NUM, "slice bound")
            return ot
        if ot in (AUDIO, VIDEO, CLIP):
            for bound in (start, stop):
                if bound is not None:
                    bt = resolve(self.expr(bound), self.subst)
                    if bt not in (NUM, DUR) and not isinstance(bt, Var):
                        self.error(bound, f"slice bound wants num or dur, got {self.pretty(bt)}")
            return AUDIO if ot == AUDIO else VIDEO
        return self.error(node, f"cannot slice {self.pretty(ot)}")

    # calls

    def call(self, node, fn, args, named) -> T.Type:
        if isinstance(fn, A.Name) and self.lookup(fn.ident) is None and fn.ident in BUILTINS:
            arg_types = [resolve(self.expr(a), self.subst) for a in args]
            if named and fn.ident not in NAMED_BUILTINS:
                self.error(node, f"{fn.ident} does not take named arguments")
            return BUILTINS[fn.ident](self, node, args, arg_types)
        if (
            getattr(node, "piped", "")
            and isinstance(fn, A.Name)
            and self.lookup(fn.ident) is None
            and fn.ident not in BUILTIN_DOCS
            and by_name(fn.ident)
        ):
            subject = args[0].ident if isinstance(args[0], A.Name) else "x"
            return self.error(
                node,
                f"unknown name {fn.ident!r}",
                hint=f"{fn.ident} is a method, so write {subject}.{fn.ident}(...)",
            )
        ft = resolve(self.expr(fn), self.subst)
        if (
            not isinstance(ft, (FnT, Var))
            and isinstance(fn, A.Name)
            and fn.ident in BUILTIN_DOCS
        ):
            return self.error(
                node,
                f"'{fn.ident}' is a {self.pretty(ft)} here, shadowing the"
                f" builtin '{fn.ident}'",
                hint="rename the binding",
            )
        return self.apply(node, ft, args, named)

    def apply(self, node, ft: T.Type, args, named, receiver=None) -> T.Type:
        """Check a call against an already-known callable type.

        A receiver is the value written before the dot, given as its node
        and the type the caller already worked out. It fills the first
        slot without being visited a second time, which would record its
        name twice and report any fault in it twice."""
        if isinstance(ft, Var):
            for a in args:
                self.expr(a)
            return Var()
        if not isinstance(ft, FnT):
            return self.error(node, f"{self.pretty(ft)} is not callable")
        if named and not ft.names:
            self.error(node, "this function's parameters have no names here")
        assigned, known = {}, {}
        if receiver is not None:
            assigned[0], known[0] = receiver
        first = len(known)
        total = len(ft.params)
        if len(args) + first > total:
            # A dot or a pipe puts one argument there that the author did
            # not write, so the count they see is one short of this one.
            if receiver is not None:
                counting = ", counting the value before the dot"
            elif getattr(node, "piped", ""):
                counting = ", counting the piped value"
            else:
                counting = ""
            return self.error(
                node,
                f"this function wants at most {total} arguments,"
                f" got {len(args) + first}{counting}",
            )
        assigned.update({i + first: a for i, a in enumerate(args)})
        for name, value in named:
            if name not in ft.names:
                self.error(node, f"this function has no parameter {name!r}")
                self.expr(value)
                continue
            i = ft.names.index(name)
            if i in assigned:
                self.error(node, f"parameter {name!r} is given twice")
                continue
            assigned[i] = value
        for i in range(ft.required):
            if i not in assigned:
                missing = ft.names[i] if i < len(ft.names) and ft.names[i] else str(i + 1)
                self.error(node, f"missing argument {missing!r}")
        for i, a in sorted(assigned.items()):
            at = known[i] if i in known else self.expr(a, ft.params[i])
            self.expect(a, at, ft.params[i], "argument")
        self.check_bounds(node, ft)
        return ft.ret

    def check_bounds(self, node, ft: FnT) -> None:
        """A bound is a promise the body already relied on, so it is judged
        here, once the arguments have said what the parameter stands for."""
        found: dict = {}
        for p in ft.params:
            T.bounded_vars(p, found)
        for v in found.values():
            got = resolve(v, self.subst)
            if not _orderable(got):
                self.error(
                    node,
                    f"{v.tyvar} must have an order, and {self.pretty(got)} has none",
                )

    def method(self, node, obj, name, args, named) -> T.Type:
        # The raw type is what a parameter is judged against. Widening a
        # literal would refuse a call that a literal union accepts.
        raw = resolve(self.expr(obj), self.subst)
        ot = T.widen(raw)
        if ot == JSONT:
            return self.error(
                node, "Json has no methods until it is converted",
                hint="raw as Receipt, or let value, issues = raw as Receipt",
            )
        if isinstance(ot, Var):
            for a in args:
                self.expr(a)
            return Var()
        if isinstance(ot, RecordT):
            # x.f(...) where f is a field holding a function. This is how a
            # module namespace calls its own functions.
            ft = dict(ot.fields).get(name)
            if ft is not None:
                self.field_occ(node, name, ft)
                return self.apply(node, T.instantiate(resolve(ft, self.subst)), args, named)
        handler = None
        if isinstance(ot, ListT):
            handler = LIST_METHODS.get(name)
        elif ot == STR:
            handler = STR_METHODS.get(name)
        elif isinstance(ot, Media):
            handler = MEDIA_METHODS.get((ot, name)) or MEDIA_METHODS.get((_base_media(ot), name))
        else:
            table = METHOD_TABLES.get(type(ot))
            handler = table.get(name) if table else None
        if handler is None:
            return self.free(node, obj, raw, name, args, named, ot)
        return handler(self, node, ot, args, named)

    def free(self, node, obj, raw, name, args, named, ot) -> T.Type:
        """A dot onto a function in scope, reached only where no method
        answered. The tables above win, so declaring a function can never
        change what a method already means, and where nothing answers at
        all the message is the one a reader got before."""
        b = self.lookup(name)
        ft = T.instantiate(resolve(b.type, self.subst)) if b is not None else None
        # A binding that is not callable is not what the author asked
        # about, so it keeps the message about the method it is not.
        if isinstance(ft, (FnT, Var)):
            self.result.occs.append(
                Occ(node.line, node.col, node.col + len(name), name,
                    b.type, b.line, b.col, b.end)
            )
            return self.apply(node, ft, args, named, receiver=(obj, raw))
        if b is None and name in BUILTINS:
            if named and name not in NAMED_BUILTINS:
                self.error(node, f"{name} does not take named arguments")
            # A builtin handler reads its argument nodes for positions and
            # literals and never types them, so the receiver's node can go
            # in beside the type already worked out for it.
            types = [raw, *(resolve(self.expr(a), self.subst) for a in args)]
            return BUILTINS[name](self, node, [obj, *args], types)
        return self.error(node, f"{self.pretty(ot)} has no method {name!r}")


Checker.ISSUE = T.record({"path": STR, "message": STR})


# builtin signatures. Each handler returns the result type and records
# its own diagnostics. They mirror install_builtins in interp.py.

# Each annotation shape, keyed on its constructor. A shape not listed
# here resolves to itself, because it holds no name to substitute.
ANNOTATIONS = {
    T.NamedT: Checker.ann_named,
    T.AppT: Checker.ann_app,
    T.AndT: Checker.ann_and,
    T.RefinedT: Checker.ann_refined,
    RecordT: Checker.ann_record,
    ListT: lambda self, t, node: ListT(self.resolve_ann(t.elem, node)),
    StreamT: lambda self, t, node: StreamT(self.resolve_ann(t.elem, node)),
    DistT: lambda self, t, node: DistT(self.resolve_ann(t.payload, node)),
    OptT: lambda self, t, node: OptT(self.resolve_ann(t.inner, node)),
    T.MapT: Checker.ann_map,
    T.SetT: Checker.ann_set,
    FnT: lambda self, t, node: FnT(
        tuple(self.resolve_ann(p, node) for p in t.params),
        self.resolve_ann(t.ret, node),
    ),
}


def _simple(param_types, ret):
    def handler(c: Checker, node, args, arg_types):
        if len(arg_types) != len(param_types):
            return c.error(node, f"wanted {len(param_types)} arguments, got {len(arg_types)}")
        for a, at, pt in zip(args, arg_types, param_types):
            c.expect(a, at, pt, "argument")
        return ret

    handler.params = param_types
    handler.ret = ret
    return handler


def _numeric_lift(c: Checker, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "wanted 1 argument")
    at = arg_types[0]
    if at in (NUM, DistT(NUM)):
        return at
    return c.error(node, f"wanted num or Dist[num], got {c.pretty(at)}")


def _round_builtin(c: Checker, node, args, arg_types):
    if len(arg_types) not in (1, 2):
        return c.error(node, "round wants (value) or (value, places)")
    at = arg_types[0]
    if at not in (NUM, DistT(NUM)):
        return c.error(node, f"round wants num or Dist[num], got {c.pretty(at)}")
    if len(args) == 2:
        c.expect(args[1], arg_types[1], NUM, "round's places")
    return at


def _choice(c: Checker, node, args, arg_types):
    if len(arg_types) != 1 or not isinstance(arg_types[0], ListT):
        return c.error(node, "choice wants a list")
    return DistT(arg_types[0].elem)


def _sample(c: Checker, node, args, arg_types):
    if len(arg_types) != 1 or not isinstance(arg_types[0], DistT):
        return c.error(node, "sample wants a distribution")
    return arg_types[0].payload


def _mean(name):
    def handler(c: Checker, node, args, arg_types):
        if len(arg_types) != 1 or arg_types[0] != DistT(NUM):
            got = c.pretty(arg_types[0]) if arg_types else "nothing"
            return c.error(node, f"{name} wants a numeric distribution, got {got}")
        return NUM

    return handler


def _prob(c: Checker, node, args, arg_types):
    if len(arg_types) == 1 and arg_types[0] in (DistT(BOOL), BOOL):
        return NUM
    return c.error(node, "p wants a boolean-valued distribution, like p(d > 3)")


def _observe(c: Checker, node, args, arg_types):
    if len(args) != 2:
        return c.error(node, "observe wants (distribution, value)", hint="observe(d, 0.3, sd: 0.1)")
    c.expect(args[0], arg_types[0], DistT(NUM), "observe's distribution")
    c.expect(args[1], arg_types[1], NUM, "observe's value")
    for name, value in node.named:
        if name != "sd":
            return c.error(node, f"observe has no argument {name!r}", hint="observe(d, 0.3, sd: 0.1)")
        c.expect(value, c.expr(value), NUM, "observe's sd")
    return DistT(BOOL)


def _ess(c: Checker, node, args, arg_types):
    if len(args) != 1 or not isinstance(arg_types[0], DistT):
        return c.error(node, "ess wants one distribution")
    return NUM


def _given(c: Checker, node, args, arg_types):
    if len(arg_types) != 2 or not isinstance(arg_types[0], DistT):
        return c.error(node, "given wants (distribution, condition)")
    c.expect(args[1], arg_types[1], DistT(BOOL), "given's condition")
    return arg_types[0]


def _distribution_view(name, *, numeric=False):
    def handler(c: Checker, node, args, arg_types):
        if len(arg_types) != 1 or not isinstance(arg_types[0], DistT):
            return c.error(node, f"{name} wants a distribution")
        if numeric and arg_types[0] != DistT(NUM):
            return c.error(node, f"{name} wants a numeric distribution")
        return VIEW

    return handler


def _slider(c: Checker, node, args, arg_types):
    if len(arg_types) != 2:
        return c.error(node, "slider wants a minimum and maximum")
    c.expect(args[0], arg_types[0], NUM, "slider minimum")
    c.expect(args[1], arg_types[1], NUM, "slider maximum")
    allowed = {"value": NUM, "step": NUM, "label": STR}
    for name, value in node.named:
        if name not in allowed:
            c.error(value, f"slider has no argument {name!r}")
        else:
            c.expect(value, c.expr(value), allowed[name], f"slider {name}")
    return NUM


def _print(c: Checker, node, args, arg_types):
    return NIL


def _fail_builtin(c: Checker, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "fail wants one message")
    c.expect(args[0], arg_types[0], STR, "fail")
    # It never returns, so it fits wherever it is written.
    return Var()


def _json_of_builtin(c: Checker, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "json_of wants one value")
    return JSONT


def _fields(c: Checker, node, args, arg_types):
    # A type parameter may well be a record: `fn insert[R](row: R)` is how a
    # function accepts any shape, so trust it and let the runtime check.
    if len(arg_types) != 1 or not isinstance(arg_types[0], (RecordT, T.TVar, Var)):
        return c.error(node, "fields wants a record")
    return ListT(STR)


def _len(c: Checker, node, args, arg_types):
    holders = (ListT, RecordT, T.MapT, T.SetT)
    if len(arg_types) == 1 and (isinstance(arg_types[0], holders) or arg_types[0] == STR):
        return NUM
    return c.error(node, "len wants a list, string, record, map or set")


def _range(c: Checker, node, args, arg_types):
    if len(arg_types) not in (1, 2, 3) or any(t != NUM for t in arg_types):
        return c.error(node, "range wants one to three numbers")
    return ListT(NUM)


def _rgb(c: Checker, node, args, arg_types):
    if len(arg_types) not in (3, 4) or any(t != NUM for t in arg_types):
        return c.error(node, "rgb wants three or four numbers, each 0 to 255")
    return COLOUR


def _minmax(name):
    def handler(c: Checker, node, args, arg_types):
        if len(arg_types) == 1 and isinstance(arg_types[0], ListT):
            c.expect(args[0], arg_types[0], ListT(NUM), name)
            return NUM
        if arg_types and all(t == NUM for t in arg_types):
            return NUM
        return c.error(node, f"{name} wants a list of numbers or several numbers")

    return handler


def _str_of(c: Checker, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "str wants 1 argument")
    return STR


def _num_of(c: Checker, node, args, arg_types):
    if len(arg_types) == 1 and arg_types[0] in (NUM, STR):
        return NUM
    return c.error(node, "num wants a number or a string")


def _map_of(c: Checker, node, args, arg_types):
    if args:
        return c.error(node, "Map takes no arguments", hint="let counts = Map()")
    return T.MapT(Var(), Var())


def _set_of(c: Checker, node, args, arg_types):
    if not args:
        return T.SetT(Var())
    if len(arg_types) != 1 or not isinstance(arg_types[0], ListT):
        return c.error(node, "Set wants nothing, or one list to start from")
    _keyable(c, node, arg_types[0].elem, "set element")
    return T.SetT(arg_types[0].elem)


BUILTINS = {
    "print": _print,
    "Map": _map_of,
    "Set": _set_of,
    "len": _len,
    "fields": _fields,
    "fail": _fail_builtin,
    "json_of": _json_of_builtin,
    "json_object": _simple([ListT(STR), ListT(JSONT)], JSONT),
    "json_names": _simple([JSONT], ListT(STR)),
    "json_at": _simple([JSONT, STR], OptT(JSONT)),
    "json_kind": _simple([JSONT], STR),
    "json_items": _simple([JSONT], ListT(JSONT)),
    "cell": _simple([], T.CELL),
    "cell_ptr": _simple([T.CELL], T.PTR),
    "cell_str": _simple([T.CELL], OptT(STR)),
    "ptr_of": _simple([NUM], T.PTR),
    "null": _simple([], T.PTR),
    "is_null": _simple([T.PTR], BOOL),
    "range": _range,
    "files": _simple([STR], ListT(STR)),
    "read": _simple([STR], STR),
    "connect": None,  # replaced below, needs named-argument handling
    "serve": _simple([NUM], StreamT(T.SOCKET)),
    "stdin": _simple([], StreamT(STR)),
    "tail": _simple([STR], StreamT(STR)),
    "watch": _simple([STR], StreamT(STR)),
    "json": _simple([STR], JSONT),
    "json_text": _simple([STR], JSONT),
    "image": _simple([STR], IMAGE),
    "rgb": _rgb,
    "colour": _simple([STR], COLOUR),
    "audio": _simple([STR], AUDIO),
    "video": _simple([STR], VIDEO),
    "gauss": _simple([NUM, NUM], DistT(NUM)),
    "uniform": _simple([NUM, NUM], DistT(NUM)),
    "bernoulli": _simple([NUM], DistT(BOOL)),
    "choice": _choice,
    "sample": _sample,
    "mean": _mean("mean"),
    "sd": _mean("sd"),
    "p": _prob,
    "prob": _prob,
    "given": _given,
    "observe": _observe,
    "ess": _ess,
    "hist": _distribution_view("hist"),
    "boxplot": _distribution_view("boxplot", numeric=True),
    "density": _distribution_view("density", numeric=True),
    "slider": _slider,
    "seed": _simple([NUM], NIL),
    "sum": _simple([ListT(NUM)], NUM),
    "min": _minmax("min"),
    "max": _minmax("max"),
    "abs": _numeric_lift,
    "round": _round_builtin,
    "floor": _numeric_lift,
    "str": _str_of,
    "num": _num_of,
    "ord": _simple([STR], NUM),
    "chr": _simple([NUM], STR),
    "json_str": _simple([JSONT], STR),
    "md5_hex": _simple([STR], STR),
    "sha1_hex": _simple([STR], STR),
    "sha256_hex": _simple([STR], STR),
}

NAMED_BUILTINS = {"slider", "observe", "connect"}
BUILTIN_DOCS = set(BUILTINS)


# media methods. Keyed by (receiver, name); Region and Clip fall back to
# their supertypes.

def _no_args(ret):
    def handler(c: Checker, node, ot, args, named):
        if args or named:
            c.error(node, f"{node.name} takes no arguments")
        return ret

    handler.params = []
    handler.ret = ret
    return handler


def _one_str(ret_for):
    def handler(c: Checker, node, ot, args, named):
        if named:
            c.error(node, f"{node.name} does not take named arguments")
        if len(args) != 1:
            return c.error(node, f"{node.name} wants one text query")
        c.expect(args[0], c.expr(args[0]), STR, node.name)
        return ret_for

    handler.params = [STR]
    handler.ret = ret_for
    return handler


def _every_named(c: Checker, node, named):
    for name, value in named:
        if name != "every":
            c.error(node, f"{node.name} only takes the named argument 'every'")
            continue
        vt = resolve(c.expr(value), c.subst)
        if vt not in (NUM, DUR) and not isinstance(vt, Var):
            c.error(node, f"every wants num or dur, got {c.pretty(vt)}")


def _video_find(c: Checker, node, ot, args, named):
    if len(args) != 1:
        return c.error(node, "find wants one text query")
    c.expect(args[0], c.expr(args[0]), STR, "find")
    _every_named(c, node, named)
    return ListT(CLIP)


def _frames(c: Checker, node, ot, args, named):
    if args:
        c.error(node, "frames takes only the named argument 'every'")
    _every_named(c, node, named)
    return ListT(IMAGE)


def _ask(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "ask wants one question or one schema record")
    arg = args[0]
    t = c.type_argument(arg) if isinstance(arg, A.Name) else None
    if t is not None:
        if ot not in (IMAGE, REGION):
            return c.error(node, "schema extraction works on images only")
        if not isinstance(t, RecordT):
            return c.error(arg, f"ask wants a record type, {arg.ident} is {c.pretty(t)}")
        return t
    if isinstance(arg, A.RecordLit):
        if ot not in (IMAGE, REGION):
            return c.error(node, "schema extraction works on images only")
        fields = {}
        mapping = {"num": NUM, "str": STR, "bool": BOOL}
        for fname, value in arg.fields:
            if fname is None or not isinstance(value, A.Str) or value.value not in mapping:
                return c.error(
                    arg,
                    f'ask schema field {fname!r} must be "num", "str" or "bool"',
                    hint='img.ask({total: "num", vendor: "str"})',
                )
            fields[fname] = OptT(mapping[value.value])
        return T.record(fields)
    at = resolve(c.expr(arg), c.subst)
    if isinstance(at, RecordT):
        return c.error(arg, "ask schemas must be record literals")
    c.expect(arg, at, STR, "ask")
    return STR


# Members a nominal type answers directly. These are the exact layer: an
# extent read from a header, a pixel's channels. None of them costs a model,
# which is why they are attributes and every model-backed operation is a
# method.
OPAQUE_ATTRS = {
    **{
        (media, name): NUM
        for media in (IMAGE, REGION)
        for name in ("width", "height", "x", "y")
    },
    (COLOUR, "r"): NUM,
    (COLOUR, "g"): NUM,
    (COLOUR, "b"): NUM,
    (COLOUR, "a"): NUM,
    (COLOUR, "luma"): NUM,
    (COLOUR, "hex"): STR,
}

MEDIA_METHODS = {
    (IMAGE, "text"): _no_args(STR),
    (IMAGE, "find"): _one_str(ListT(REGION)),
    (IMAGE, "count"): _one_str(DistT(NUM)),
    (IMAGE, "describe"): _no_args(STR),
    (IMAGE, "ask"): _ask,
    (IMAGE, "pixels"): _no_args(ListT(COLOUR)),
    (AUDIO, "text"): _no_args(TRANSCRIPT),
    (AUDIO, "find"): _one_str(ListT(DUR)),
    (AUDIO, "describe"): _no_args(STR),
    (AUDIO, "ask"): _ask,
    (TRANSCRIPT, "find"): _one_str(ListT(DUR)),
    (VIDEO, "text"): _no_args(TRANSCRIPT),
    (VIDEO, "find"): _video_find,
    (VIDEO, "frames"): _frames,
    (VIDEO, "describe"): _no_args(STR),
    (VIDEO, "ask"): _ask,
}


def _list_map(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "map wants one function")
    u = Var()
    c.expect(args[0], c.expr(args[0]), FnT((ot.elem,), u), "map")
    return ListT(resolve(u, c.subst))


def _list_filter(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "filter wants one function")
    c.expect(args[0], c.expr(args[0]), FnT((ot.elem,), BOOL), "filter")
    return ot


def _list_join(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "join wants one separator string")
    c.expect(node, ot.elem, STR, "join")
    c.expect(args[0], c.expr(args[0]), STR, "join")
    return STR


def _list_reduce(c: Checker, node, ot, args, named):
    if named or len(args) != 2:
        return c.error(node, "reduce wants a function and an initial value")
    acc = resolve(c.expr(args[1]), c.subst)
    c.expect(args[0], c.expr(args[0]), FnT((acc, ot.elem), acc), "reduce")
    return resolve(acc, c.subst)


# The types a tally can key on: value equality, and a presentation a
# reader recognises. Records are the interesting exclusion, and grouping
# records by a key is a different feature.
TALLIABLE = (NUM, STR, BOOL, DUR, COLOUR)


def _list_tally(c: Checker, node, ot, args, named):
    if args or named:
        return c.error(node, "tally takes no arguments")
    elem = ot.elem
    if not isinstance(elem, Var) and elem not in TALLIABLE:
        return c.error(
            node,
            f"tally wants values that compare by value, got {c.pretty(elem)}",
            hint="num, str, bool, dur and Colour do",
        )
    return ListT(T.record({"value": elem, "count": NUM}))

# The types `<` accepts, which is what sorting and min/max need. A type
# variable is still open, so it passes and the unifier decides later.
ORDERABLE = (NUM, STR, DUR)


def _orderable(t) -> bool:
    if isinstance(t, T.TVar):
        return t.bound == "ord"
    # A tuple compares position by position, so it has an order exactly
    # when every position does. That is what makes it a map key.
    if isinstance(t, T.TupleT):
        return all(_orderable(part) for part in t.parts)
    return isinstance(t, Var) or t in ORDERABLE


def _keyable(c: Checker, node, t, what: str) -> None:
    """monty hashes exactly the types it can order, so one rule serves
    both. An unresolved key is judged wherever it is pinned down."""
    got = resolve(t, c.subst)
    if not isinstance(got, Var) and not _orderable(got):
        c.error(node, f"a {what} must have an order, and {c.pretty(got)} has none")


def _order_hint(t, fallback: str) -> str:
    """A type parameter with no bound is one word away from working, so
    point at the word rather than at the by: escape hatch."""
    if isinstance(t, T.TVar):
        return f"declare it [{t.name}: ord]"
    return fallback


def _list_sort(c: Checker, node, ot, args, named):
    if args:
        return c.error(
            node, "sort takes no positional arguments", hint="xs.sort(by: fn(o) => o.total)"
        )
    if any(name not in ("by", "desc") for name, _ in named):
        return c.error(node, "sort takes by: and desc:", hint="xs.sort(by: fn(o) => o.total, desc: true)")
    by = None
    for name, value in named:
        if name == "by":
            by = value
        else:
            c.expect(value, c.expr(value), BOOL, "sort's desc")
    if by is None:
        if not _orderable(ot.elem):
            return c.error(
                node,
                f"cannot sort {c.pretty(ot)}, {c.pretty(ot.elem)} has no order",
                hint=_order_hint(ot.elem, "xs.sort(by: fn(o) => o.total)"),
            )
        return ot
    key = Var()
    c.expect(by, c.expr(by), FnT((ot.elem,), key), "sort's by")
    found = resolve(key, c.subst)
    if not _orderable(found):
        return c.error(node, f"sort's by returns {c.pretty(found)}, which has no order")
    return ot


def _list_extreme(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, f"{node.name} takes no arguments")
    if not _orderable(ot.elem):
        return c.error(
            node, f"cannot take the {node.name} of {c.pretty(ot)}",
            hint=_order_hint(ot.elem, f"xs.{node.name}_by(fn(o) => o.total)"),
        )
    return OptT(ot.elem)


def _list_extreme_by(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, f"{node.name} wants one key function", hint="xs.max_by(fn(o) => o.total)")
    key = Var()
    c.expect(args[0], c.expr(args[0]), FnT((ot.elem,), key), f"{node.name}'s key")
    found = resolve(key, c.subst)
    if not _orderable(found):
        return c.error(node, f"{node.name}'s key returns {c.pretty(found)}, which has no order")
    return OptT(ot.elem)


def _list_no_args(ret):
    def handler(c: Checker, node, ot, args, named):
        if named or args:
            return c.error(node, f"{node.name} takes no arguments")
        return ret(ot)

    return handler


def _list_predicate(ret):
    def handler(c: Checker, node, ot, args, named):
        if named or len(args) != 1:
            return c.error(node, f"{node.name} wants one function")
        c.expect(args[0], c.expr(args[0]), FnT((ot.elem,), BOOL), node.name)
        return ret(ot)

    return handler


def _list_element(ret):
    def handler(c: Checker, node, ot, args, named):
        if named or len(args) != 1:
            return c.error(node, f"{node.name} wants one value to look for")
        c.expect(args[0], c.expr(args[0]), ot.elem, node.name)
        return ret(ot)

    return handler


def _list_count_arg(ret):
    def handler(c: Checker, node, ot, args, named):
        if named or len(args) != 1:
            return c.error(node, f"{node.name} wants one whole number")
        c.expect(args[0], c.expr(args[0]), NUM, node.name)
        return ret(ot)

    return handler


def _list_unique(c: Checker, node, ot, args, named):
    # The key only has to be comparable for equality, and every monty value
    # is, so `by` puts no constraint on what it returns.
    if args or any(name != "by" for name, _ in named):
        return c.error(
            node, "unique takes no positional arguments", hint="xs.unique(by: fn(o) => o.id)"
        )
    if named:
        c.expect(named[0][1], c.expr(named[0][1]), FnT((ot.elem,), Var()), "unique's by")
    return ot


def _list_compact(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, "compact takes no arguments")
    inner = resolve(ot.elem, c.subst)
    if isinstance(inner, Var):
        return ListT(Var())
    if not isinstance(inner, OptT):
        return c.error(node, f"cannot compact {c.pretty(ot)}, none of it can be missing")
    return ListT(inner.inner)


def _list_chunk(c: Checker, node, ot, args, named):
    by = [value for name, value in named if name == "by"]
    if len(by) != len(named) or len(args) + len(by) != 1:
        return c.error(
            node,
            "chunk wants a size or a by, and not both",
            hint="xs.chunk(3) or xs.chunk(by: fn(o) => o.grade)",
        )
    if args:
        c.expect(args[0], c.expr(args[0]), NUM, "chunk")
    else:
        c.expect(by[0], c.expr(by[0]), FnT((ot.elem,), Var()), "chunk's by")
    return ListT(ot)


def _list_flatten(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, "flatten takes no arguments")
    if not isinstance(ot.elem, (ListT, Var)):
        return c.error(node, f"cannot flatten {c.pretty(ot)}, its elements are not lists")
    return ot.elem if isinstance(ot.elem, ListT) else ListT(Var())


def _list_flat_map(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "flat_map wants one function returning a list")
    u = Var()
    c.expect(args[0], c.expr(args[0]), FnT((ot.elem,), ListT(u)), "flat_map")
    return ListT(resolve(u, c.subst))


def _list_sum(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, "sum takes no arguments")
    c.expect(node, ot, ListT(NUM), "sum")
    return NUM


def _list_sum_by(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "sum_by wants one key function", hint="xs.sum_by(fn(o) => o.total)")
    c.expect(args[0], c.expr(args[0]), FnT((ot.elem,), NUM), "sum_by's key")
    return NUM


LIST_METHODS = {
    "tally": _list_tally,
    "map": _list_map,
    "filter": _list_filter,
    "reduce": _list_reduce,
    "join": _list_join,
    "sort": _list_sort,
    "reverse": _list_no_args(lambda ot: ot),
    "unique": _list_unique,
    "compact": _list_compact,
    "pairs": _list_no_args(lambda ot: ListT(ot)),
    "first": _list_no_args(lambda ot: OptT(ot.elem)),
    "last": _list_no_args(lambda ot: OptT(ot.elem)),
    "flatten": _list_flatten,
    "flat_map": _list_flat_map,
    "sum": _list_sum,
    "sum_by": _list_sum_by,
    "min": _list_extreme,
    "max": _list_extreme,
    "min_by": _list_extreme_by,
    "max_by": _list_extreme_by,
    "find": _list_predicate(lambda ot: OptT(ot.elem)),
    "any": _list_predicate(lambda _: BOOL),
    "all": _list_predicate(lambda _: BOOL),
    "count": _list_predicate(lambda _: NUM),
    "contains": _list_element(lambda _: BOOL),
    "index_of": _list_element(lambda _: OptT(NUM)),
    "chunk": _list_chunk,
    "windows": _list_count_arg(lambda ot: ListT(ot)),
    "stride": _list_count_arg(lambda ot: ot),
    "take": _list_count_arg(lambda ot: ot),
    "drop": _list_count_arg(lambda ot: ot),
}


def _str_lines(c: Checker, node, ot, args, named):
    if args or named:
        return c.error(node, "lines takes no arguments")
    return ListT(STR)


def _str_split(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "split wants one separator string")
    c.expect(args[0], c.expr(args[0]), STR, "split")
    return ListT(STR)


def _stream_take(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "take wants a count")
    c.expect(args[0], c.expr(args[0]), NUM, "take")
    return ot


def _str_fold(c: Checker, node, ot, args, named):
    if args or named:
        return c.error(node, f"{node.name} takes no arguments")
    return STR


def _str_matches(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, f"{node.name} wants one pattern string")
    c.expect(args[0], c.expr(args[0]), STR, node.name)
    return BOOL if node.name == "matches" else OptT(STR)


def _str_replace(c: Checker, node, ot, args, named):
    if named or len(args) != 2:
        return c.error(node, "replace wants (from, to)")
    for arg in args:
        c.expect(arg, c.expr(arg), STR, "replace")
    return STR


def _str_affix(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        what = "prefix" if node.name == "starts_with" else "suffix"
        return c.error(node, f"{node.name} wants one {what} string")
    c.expect(args[0], c.expr(args[0]), STR, node.name)
    return BOOL


def _str_index_of(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "index_of wants one string to look for")
    c.expect(args[0], c.expr(args[0]), STR, "index_of")
    return OptT(NUM)


def _str_repeat(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "repeat wants a count")
    c.expect(args[0], c.expr(args[0]), NUM, "repeat")
    return STR


def _str_pad(c: Checker, node, ot, args, named):
    if named or len(args) not in (1, 2):
        return c.error(node, f"{node.name} wants (width) or (width, fill)")
    c.expect(args[0], c.expr(args[0]), NUM, f"{node.name}'s width")
    if len(args) == 2:
        c.expect(args[1], c.expr(args[1]), STR, f"{node.name}'s fill")
    return STR


def _str_one_str(ret):
    def handler(c: Checker, node, ot, args, named):
        if named or len(args) != 1:
            return c.error(node, f"{node.name} wants one string")
        c.expect(args[0], c.expr(args[0]), STR, node.name)
        return ret

    return handler


STR_METHODS = {
    "lines": _str_lines,
    "split": _str_split,
    "lower": _str_fold,
    "upper": _str_fold,
    "trim": _str_fold,
    "trim_start": _str_fold,
    "trim_end": _str_fold,
    "reverse": _str_fold,
    "title": _str_fold,
    "chars": _str_lines,
    "words": _str_lines,
    "matches": _str_matches,
    "search": _str_matches,
    "replace": _str_replace,
    "starts_with": _str_affix,
    "ends_with": _str_affix,
    "index_of": _str_index_of,
    "repeat": _str_repeat,
    "pad_start": _str_pad,
    "pad_end": _str_pad,
    "contains": _str_one_str(BOOL),
    "count": _str_one_str(NUM),
    "find_all": _str_one_str(ListT(STR)),
    "count_matches": _str_one_str(NUM),
}
STREAM_METHODS = {"take": _stream_take}


def _keyed_method(want, ret, what: str):
    """A method taking exactly the map's key or the set's element."""

    def handler(c: Checker, node, ot, args, named):
        if named or len(args) != 1:
            return c.error(node, f"{node.name} wants one {what}")
        c.expect(args[0], c.expr(args[0]), want(ot), node.name)
        _keyable(c, node, want(ot), what)
        return ret(ot)

    return handler


_MAP_KEY = (lambda ot: ot.key, "map key")
_SET_ELEM = (lambda ot: ot.elem, "set element")

MAP_METHODS = {
    "get": _keyed_method(_MAP_KEY[0], lambda ot: OptT(ot.value), _MAP_KEY[1]),
    "has": _keyed_method(_MAP_KEY[0], lambda _: BOOL, _MAP_KEY[1]),
    "remove": _keyed_method(_MAP_KEY[0], lambda _: BOOL, _MAP_KEY[1]),
    "keys": _list_no_args(lambda ot: ListT(ot.key)),
    "values": _list_no_args(lambda ot: ListT(ot.value)),
}

SET_METHODS = {
    "add": _keyed_method(_SET_ELEM[0], lambda _: BOOL, _SET_ELEM[1]),
    "has": _keyed_method(_SET_ELEM[0], lambda _: BOOL, _SET_ELEM[1]),
    "remove": _keyed_method(_SET_ELEM[0], lambda _: BOOL, _SET_ELEM[1]),
    "items": _list_no_args(lambda ot: ListT(ot.elem)),
}

METHOD_TABLES = {
    StreamT: STREAM_METHODS,
    T.MapT: MAP_METHODS,
    T.SetT: SET_METHODS,
}

def _connect_builtin(c: Checker, node, args, arg_types):
    if len(args) != 2:
        return c.error(
            node, "connect wants (host, port)", hint='connect("127.0.0.1", 8080, timeout: 5s)'
        )
    c.expect(args[0], arg_types[0], STR, "connect's host")
    c.expect(args[1], arg_types[1], NUM, "connect's port")
    for name, value in node.named:
        if name == "timeout":
            c.expect(value, c.expr(value), DUR, "connect's timeout")
        elif name == "tls":
            c.expect(value, c.expr(value), BOOL, "connect's tls")
        else:
            return c.error(
                node, f"connect has no argument {name!r}", hint="timeout: 5s, tls: true"
            )
    return T.SOCKET


BUILTINS["connect"] = _connect_builtin


def _socket_send(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "send wants one string")
    c.expect(args[0], c.expr(args[0]), STR, "send")
    return NIL


def _socket_lines(c: Checker, node, ot, args, named):
    if args:
        return c.error(node, "lines takes no positional arguments", hint="lines(idle: 5s)")
    for name, value in named:
        if name != "idle":
            return c.error(node, f"lines has no argument {name!r}", hint="lines(idle: 5s)")
        c.expect(value, c.expr(value), DUR, "lines' idle")
    return StreamT(STR)


def _socket_close(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, "close takes no arguments")
    return NIL


def _socket_read_line(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, "read_line takes no arguments")
    return OptT(STR)


def _socket_read(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, f"{node.name} wants a byte count")
    c.expect(args[0], c.expr(args[0]), NUM, node.name)
    return STR if node.name == "read" else ListT(NUM)


def _socket_read_all(c: Checker, node, ot, args, named):
    if named or args:
        return c.error(node, "read_all takes no arguments")
    return STR


def _socket_send_raw(c: Checker, node, ot, args, named):
    if named or len(args) != 1:
        return c.error(node, "send_raw wants a list of bytes")
    c.expect(args[0], c.expr(args[0]), ListT(NUM), "send_raw")
    return NIL


MEDIA_METHODS[(T.SOCKET, "send")] = _socket_send
MEDIA_METHODS[(T.SOCKET, "lines")] = _socket_lines
MEDIA_METHODS[(T.SOCKET, "close")] = _socket_close
MEDIA_METHODS[(T.SOCKET, "read_line")] = _socket_read_line
MEDIA_METHODS[(T.SOCKET, "read")] = _socket_read
MEDIA_METHODS[(T.SOCKET, "read_raw")] = _socket_read
MEDIA_METHODS[(T.SOCKET, "read_all")] = _socket_read_all
MEDIA_METHODS[(T.SOCKET, "send_raw")] = _socket_send_raw


#: Names a doc comment may reference beyond the scopes and declared types.
DOC_TARGETS = (
    set(BUILTINS)
    | {name for _, name in MEDIA_METHODS}
    | set(LIST_METHODS)
    | set(STR_METHODS)
    | set(STREAM_METHODS)
    | set(MAP_METHODS)
    | set(SET_METHODS)
    | {"num", "str", "bool", "dur", "Json", "Image", "Region", "Colour", "Audio", "Video",
       "Clip", "Transcript", "Stream", "Dist", "list"}
    | {"match", "missing", "if", "for", "while", "fn", "let", "type", "use",
       "test", "assert", "yield", "as", "where", "to", "in", "or", "and", "not",
       "near", "within"}
    | {"@", "~", "??", "&", "|>"}
)
