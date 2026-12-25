"""Static checker. Two jobs in one walk, name resolution (definitions,
uses, unknown names) and bottom-up type synthesis checked against
annotations. Errors accumulate per statement so the LSP can show many."""

from dataclasses import dataclass, field

from . import ast as A
from . import exhaustive as X
from . import ffi
from . import types as T
from .builtins import (
    BUILTIN_DOCS,
    BUILTINS,
    DOC_TARGETS,
    NAMED_BUILTINS,
    PURE_PRED_BUILTINS,
)
from .errors import MontyError
from .methods import check_method, keyable, lookup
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
    DistT,
    FnT,
    ListT,
    OptT,
    RecordT,
    StreamT,
    Var,
    assignable,
    orderable,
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
    row_copy: bool = False  # a loop's own copy of a table row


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


MEDIA_SIM = (IMAGE, REGION, AUDIO, TRANSCRIPT, VIDEO, CLIP)
#: The operators whose two sides must be in the same unit.
UNIT_SHARING = frozenset({"+", "-", "%", "==", "!=", "<", "<=", ">", ">=", "??"})
#: The operators that work through a column a value at a time.
COLUMN_OPS = frozenset(
    {"+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "and", "or"}
)
EVIDENCE_HINT = "if p(d) > 0.9 { } or if (d) @ 0.9 { }"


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


def _written_out(node) -> bool:
    """Whether an expression is numbers and arithmetic on them, 180 / 3.14."""
    if isinstance(node, A.Binary):
        return node.op in "+-*/%" and _written_out(node.left) and _written_out(node.right)
    if isinstance(node, A.Unary):
        return node.op == "-" and _written_out(node.operand)
    return isinstance(node, A.Num)


#: What a failed conversion reports, one entry per field that did not fit.
ISSUE = T.record({"path": STR, "message": STR})


def _num_dist(t: T.Type) -> bool:
    """A number, or a distribution over one."""
    return T.numeric(t.payload if isinstance(t, DistT) else t)


def _lift(lt: T.Type, rt: T.Type) -> tuple:
    """The two payloads and whether either side was a distribution, so an
    operator can be typed on the payloads and lifted back afterwards."""
    return (
        lt.payload if isinstance(lt, DistT) else lt,
        rt.payload if isinstance(rt, DistT) else rt,
        isinstance(lt, DistT) or isinstance(rt, DistT),
    )


def _unit_clash(have: T.Type, want: T.Type):
    """The first place `as` would relabel one unit as another. Giving a
    bare number a unit is fine, and so is taking the unit off."""
    have, want = T.widen(have), T.widen(want)
    if isinstance(have, T.QuantityT) and isinstance(want, T.QuantityT):
        return (have, want) if have != want else None
    if isinstance(have, OptT) or isinstance(want, OptT):
        return _unit_clash(*(t.inner if isinstance(t, OptT) else t for t in (have, want)))
    if isinstance(have, RecordT) and isinstance(want, RecordT):
        held = dict(have.fields)
        pairs = [(held[name], ft) for name, ft in want.fields if name in held]
    elif type(have) is type(want) and isinstance(have, (ListT, T.ColumnT, T.TableT)):
        pairs = [(have.elem, want.elem)]
    else:
        return None
    return next((c for h, w in pairs if (c := _unit_clash(h, w)) is not None), None)


def _conversion_hint(have: T.Type, want: T.Type) -> str:
    per = T.pretty_type(T.multiply(want, have, -1))
    return f"multiply by a rate, let per: {per} = ..."


def _access_path(node) -> list | None:
    """The names along `r.tax.amount`, root first, or None for anything
    that is not a field path rooted at a name."""
    if isinstance(node, A.Name):
        return [node.ident]
    if isinstance(node, A.Attr):
        head = _access_path(node.obj)
        return None if head is None else [*head, node.name]
    return None


def _narrow_path(t: T.Type, fields: list, leaf, subst: dict):
    """The type t becomes once the optional at the end of the field path
    is replaced by what `leaf` makes of it, or None when the path does
    not end at an optional inside records."""
    t = resolve(t, subst)
    if not fields:
        return leaf(t) if isinstance(t, OptT) else None
    if not isinstance(t, RecordT):
        return None
    present = dict(t.fields)
    if fields[0] not in present:
        return None
    inner = _narrow_path(present[fields[0]], fields[1:], leaf, subst)
    if inner is None:
        return None
    present[fields[0]] = inner
    return RecordT(tuple(sorted(present.items())), t.defaults)


def _hole_ids(stmts) -> set:
    """The ids of every node holding a typed hole. `expr` asks this of
    each argument, element and field it threads an expected type into,
    and walking those subtrees one at a time costs more than one pass."""
    ids: set = set()

    def walk(value) -> bool:
        found = isinstance(value, A.Hole)
        if isinstance(value, A.Node):
            for part in vars(value).values():
                found = walk(part) or found
            if found:
                ids.add(id(value))
        elif isinstance(value, (list, tuple)):
            for part in value:
                found = walk(part) or found
        return found

    walk(stmts)
    return ids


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
        # Outlives _reset because register runs before it, over the same
        # statements, and the ids are only stable while they are alive.
        self.hole_ids: set = set()
        self.in_constraint = False  # inside a where predicate

    # public API

    def check_program(self, stmts: list) -> CheckResult:
        self.hole_ids = _hole_ids(stmts)
        self._reset()
        saved = dict(self.module)
        saved_types = dict(self.type_defs)
        saved_sites = dict(self.type_sites)
        self.register(stmts)
        self._reset()
        for stmt in stmts:
            self.stmt(stmt)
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
                    except MontyError:
                        pass
            self.subst = {}

    # infrastructure

    def error(self, node, message: str, hint: str | None = None, cycle: bool = False):
        end = node.col + (len(node.ident) if isinstance(node, A.Name) else 1)
        self.result.diags.append(Diag(node.line, node.col, end, message, hint, cycle))
        return Var()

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

    def _agree(self, a: T.Type, b: T.Type) -> bool:
        """Whether a value of either type fits the other's slot."""
        return assignable(a, b, self.subst) or assignable(b, a, self.subst)

    def expect(self, node, src: T.Type, dst: T.Type, what: str):
        if self._literal_against(node, resolve(dst, self.subst), what):
            return
        if _literal_value(node) == 0 and T.numeric(resolve(dst, self.subst)):
            return  # zero of anything is zero, so it needs no unit
        if self._fresh_record_against(node, src, dst, what):
            return
        if self._fresh_table_against(node, src, dst, what):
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

    def _fresh_table_against(self, node, src: T.Type, dst: T.Type, what: str) -> bool:
        """Check `Table(...)` against a declared table a field at a time.
        The call copies what it is given, so nothing else can hold the rows
        and a num may fill a num? column."""
        rsrc, rdst = resolve(src, self.subst), resolve(dst, self.subst)
        if not (
            isinstance(node, A.Call) and isinstance(node.fn, A.Name) and node.fn.ident == "Table"
            and self.lookup("Table") is None and node.args
            and isinstance(rsrc, T.TableT) and isinstance(rdst, T.TableT)
            and isinstance(rsrc.elem, RecordT) and isinstance(rdst.elem, RecordT)
        ):
            return False
        source = node.args[0]
        if isinstance(source, A.ListLit):
            for item in source.items:
                self.expect(item, self.result.node_types[id(item)], rdst.elem, what)
            return True
        have = dict(rsrc.elem.fields)
        if not all(
            name in have and assignable(have[name], wanted, self.subst)
            for name, wanted in rdst.elem.fields
        ):
            self.error(node, f"{what} wants {self.pretty(rdst)}, got {self.pretty(rsrc)}")
        return True

    def under_annotation(self, node, src: T.Type, dst: T.Type) -> T.Type:
        """The type of a value whose own type is written beside it. A
        number written out there takes the unit it is annotated with. An
        argument does not, because its unit is out of sight in the
        signature and that is where degrees get passed for radians."""
        want = resolve(dst, self.subst)
        if isinstance(want, OptT):
            want = want.inner
        want, have = T.widen(want), resolve(src, self.subst)
        if isinstance(want, T.QuantityT) and have == NUM:
            out = want if _written_out(node) else have
        elif isinstance(node, A.ListLit) and isinstance(want, ListT) and node.items:
            held = [self.under_annotation(i, self.node_type(i), want.elem) for i in node.items]
            out = ListT(want.elem) if all(h == T.widen(want.elem) for h in held) else have
        elif isinstance(node, A.RecordLit) and isinstance(have, RecordT):
            wanted = dict(want.fields) if isinstance(want, RecordT) else {}
            out = T.record({**dict(have.fields), **{
                name: self.under_annotation(value, self.node_type(value), wanted[name])
                for name, value in node.fields if name in wanted
            }})
        elif isinstance(node, A.Call) and isinstance(have, (T.TableT, T.ColumnT)) and node.args:
            out = self._made_under(node.args[0], have, want)
        else:
            return src
        self.result.node_types[id(node)] = out
        return out

    def _made_under(self, source, have: T.Type, want: T.Type) -> T.Type:
        """Table(...) or Column(...) written out under an annotation. Every
        value is judged against the one element type."""
        if type(have) is not type(want):
            return have
        if isinstance(source, A.ListLit):
            held = self.under_annotation(source, self.node_type(source), ListT(want.elem))
            rows = [self.node_type(item) for item in source.items]
            if isinstance(want, T.TableT) and rows and all(row == rows[0] for row in rows):
                return T.TableT(rows[0])
            return type(have)(held.elem)
        if isinstance(source, A.RecordLit) and isinstance(want.elem, RecordT):
            columns = T.record({name: ListT(ft) for name, ft in want.elem.fields})
            held = self.under_annotation(source, self.node_type(source), columns)
            return T.TableT(T.record({name: ft.elem for name, ft in held.fields}))
        return have

    def node_type(self, node) -> T.Type:
        return resolve(self.result.node_types[id(node)], self.subst)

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

    def ann_quantity(self, t, node):
        """A name in the brackets is a type parameter if one is in scope,
        and a unit otherwise. Units need no declaring."""
        factors = []
        for atom, power in t.factors:
            if isinstance(atom, str):
                if atom in self.type_defs:
                    return self.error(node, f"{atom} is a type, and num[...] wants a unit")
                scopes = (s[atom] for s in reversed(self.tyvar_scopes) if atom in s)
                atom = next(scopes, atom)
            factors.append((atom, power))
        return T.quantity(factors)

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
        return T.record(fields, t.defaults)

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
        self.in_constraint = True
        try:
            pt = resolve(self.expr(refined.pred), self.subst)
        finally:
            self.scopes = saved_scopes
            self.in_constraint = False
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

    def let_pair(self, s, first: str, second: str, value):
        """let value, issues = expr as T. Taking the issues is what stops
        a failed conversion from raising."""
        self.expr(value.expr)
        t = self.resolve_ann(value.type, value)
        if isinstance(t, (ListT, T.TableT)):
            first_type = t  # the rows that fit, in order
        else:
            first_type = OptT(t) if not isinstance(t, OptT) else t
        pairs = ((first, first_type, s.col), (second, ListT(ISSUE), s.second_col))
        for name, nt, col in pairs:
            self.bind_name(name, nt, s, col)

    # statements

    def check_doc(self, s, doc: str) -> None:
        """Resolve every [name] reference a doc comment makes."""
        import difflib
        import re

        candidates = None
        # A bracket straight after a name is monty code, num[deg] or xs[i].
        for m in re.finditer(r"(?<!\w)\[([A-Za-z_][\w.]*|@|~|\?\?|&|\|>)\](?!\()", doc):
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

    def bind_name(self, name: str, t: T.Type, node, col: int | None = None) -> None:
        """Declare a name, and record the definition it is. `col` is for a
        name that sits somewhere other than the start of its statement."""
        col = node.col if col is None else col
        end = col + len(name)
        self.declare(name, Binding(t, node.line, col, end))
        self.result.occs.append(Occ(node.line, col, end, name, t, node.line, col, end))

    def _use_occ(self, node, name: str, binding: Binding) -> None:
        """Record a mention of a name, pointing back at its definition."""
        self.result.occs.append(
            Occ(node.line, node.col, node.col + len(name), name,
                binding.type, binding.line, binding.col, binding.end)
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
                self.assign(target, self.zero_for(target, value, self.expr(value)))
            case A.FnDef():
                self.fn_def(s)
            case A.If():
                self.if_stmt(s)
            case A.For(iterable=iterable, body=body):
                self.for_stmt(s, iterable, body)
            case A.Foreign(decls=decls):
                self.foreign_stmt(decls)
            case A.NativeType(name=name):
                self.bind_type(name, T.Opaque(name), s)
            case A.NativeFn(name=name, params=params_ast, ret_ann=ret_ann):
                self.native_fn(s, name, params_ast, ret_ann, s.tyvars, s.bounds)
            case A.Use(path=spec, alias=alias):
                self.use_stmt(s, spec, alias)
            case A.Hook(body=body):
                self.hook_stmt(s, body)
            case A.TestDef(name=name, body=body, cases=cases):
                self.test_def(s, name, body, cases)
            case A.Assert(expr=expr):
                self.assert_stmt(expr)
            case A.AssertFails(body=body):
                self.block(body)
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
            vt = self.under_annotation(value, self.expr(value, ann), ann)
            if not self.json_fits(vt, ann):
                self.expect(value, vt, ann, f"let {name}")
            vt = ann
        else:
            vt = self.expr(value)
        self.bind_name(name, vt, s)

    def for_stmt(self, s, iterable, body: list) -> None:
        seq = self.expr(iterable)
        elem = self.loop_element(s, seq)
        self.scopes.append({})
        self.bind_pattern(s.target, elem)
        if isinstance(resolve(seq, self.subst), T.TableT) and isinstance(s.target, A.PBind):
            self.scopes[-1][s.target.name].row_copy = True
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

    def hook_stmt(self, s, body: list) -> None:
        if self.result.test_names:
            self.error(
                s,
                f"{s.word!r} must come before the tests it wraps",
                hint="move it above the first test in the file",
            )
        self.hooks.append((s.word, body))

    def run_hooks(self, want: str) -> None:
        for kind, body in self.hooks:
            if kind == want:
                for inner in body:
                    self.stmt(inner)

    def test_def(self, s, name: str, body: list, cases) -> None:
        if name in self.result.test_names:
            self.error(s, f"duplicate test name {name!r}")
        self.result.test_names.add(name)
        self.scopes.append({})
        if cases is not None:
            self.bind_pattern(s.target, self.loop_element(s, self.expr(cases)))
        # before/after share the test's scope, so a value the setup
        # declares is visible to the body and to the teardown.
        self.run_hooks("before")
        for inner in body:
            self.stmt(inner)
        self.run_hooks("after")
        self.scopes.pop()

    def assert_stmt(self, expr) -> None:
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
        if isinstance(it, (ListT, StreamT, T.SetT, T.TableT, T.ColumnT)):
            return it.elem
        if isinstance(it, T.MapT):
            return it.key
        if it == STR:
            return STR
        if isinstance(it, Var):
            return Var()
        return self.error(node, f"cannot loop over {self.pretty(it)}")

    def fn_def(self, s: A.FnDef):
        self._check_fn_body(
            s, s.params, s.body, s.ret_ann, name=s.name, tyvars=s.tyvars, bounds=s.bounds
        )

    def _check_fn_body(
        self, node, params_ast, body, ret_ann, *, name=None, tyvars=(), bounds=()
    ) -> FnT:
        """Type a function's parameters, body and return. A named function
        is declared before its body is checked, so it can call itself."""
        if tyvars:
            self.tyvar_scopes.append(_tyvar_scope(tyvars, bounds))
        params = []
        for p in params_ast:
            if p.ann is None:
                whose = f"{name!r}" if name else "an anonymous fn"
                self.error(
                    node,
                    f"parameter {p.name!r} of {whose} needs a type annotation",
                    hint=(
                        f"fn {name}({p.name}: num, ...)" if name
                        else "fn(x: num) { return x * 2 }"
                    ),
                )
                params.append(Var())
            else:
                params.append(self.resolve_ann(p.ann, node))
        names, min_args = self.param_metadata(params_ast, params)
        ret = self.resolve_ann(ret_ann, node) if ret_ann is not None else Var()
        elem = self.generator_elem(node, body, ret_ann, ret)
        if elem is not None:
            ret = StreamT(elem)
        fn_type = FnT(tuple(params), ret, tyvars, bounds, names, min_args)
        if name is not None:
            self.bind_name(name, fn_type, node)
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
            whose = f" {name!r}" if name else ""
            self.error(
                node,
                f"function{whose} can finish without returning {self.pretty(resolved_ret)}",
            )
        if tyvars:
            self.tyvar_scopes.pop()
        if isinstance(ret, Var) and ret.id not in self.subst:
            self.subst[ret.id] = NIL
        return fn_type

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
                    p.default,
                    self.under_annotation(p.default, self.expr(p.default), resolved[i]),
                    resolved[i],
                    f"the default for {p.name!r}",
                )
        return tuple(names), min_args

    def bind_params(self, params_ast, resolved):
        for p, pt in zip(params_ast, resolved):
            if p.pattern is not None:
                self.bind_pattern(p.pattern, pt)
                continue
            self.bind_name(p.name, pt, p)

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
                self.bind_name(name, vt, pat)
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
        return self._check_fn_body(node, params_ast, body, ret_ann)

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
            if not self._agree(at, result):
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
        elif isinstance(ct, T.ColumnT) and ct.elem == BOOL:
            self.error(
                node,
                "a column of bools is many answers, and a condition wants one",
                hint="(t.x > 0).all() or (t.x > 0).any()",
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
        """What a condition proves about an optional in each branch, as
        the bindings each branch runs under.

        `x == missing` and `x != missing` narrow x, and `r.tax != missing`
        narrows the field, which rebinds r to a record whose tax is
        present. `not` swaps the branches, `and` proves both of its sides
        in the then branch, and `or` refutes both in the else branch."""
        if isinstance(cond, A.Unary) and cond.op == "not":
            inner = self.narrowing(cond.operand)
            return {"then": inner.get("else", {}), "else": inner.get("then", {})}
        if isinstance(cond, A.Binary) and cond.op in ("and", "or"):
            left, right = self.narrowing(cond.left), self.narrowing(cond.right)
            proven = "then" if cond.op == "and" else "else"
            return {proven: {**left.get(proven, {}), **right.get(proven, {})}}
        if not isinstance(cond, A.Binary) or cond.op not in ("==", "!="):
            return {}
        if isinstance(cond.right, A.Missing):
            path = _access_path(cond.left)
        elif isinstance(cond.left, A.Missing):
            path = _access_path(cond.right)
        else:
            path = None
        if path is None:
            return {}
        root, *fields = path
        b = self.lookup(root)
        if b is None:
            return {}
        bt = resolve(b.type, self.subst)
        present = _narrow_path(bt, fields, lambda opt: opt.inner, self.subst)
        absent = _narrow_path(bt, fields, lambda opt: MISSING, self.subst)
        if present is None or absent is None:
            return {}
        is_present = Binding(present, b.line, b.col, b.end)
        is_missing = Binding(absent, b.line, b.col, b.end)
        if cond.op == "==":
            return {"then": {root: is_missing}, "else": {root: is_present}}
        return {"then": {root: is_present}, "else": {root: is_missing}}

    def assign(self, target, vt: T.Type):
        match target:
            case A.Name(ident=ident):
                b = self.lookup(ident)
                if b is None:
                    self.error(target, f"unknown name {ident!r}", hint=f"let {ident} = ...")
                    return
                self.expect(target, vt, b.type, ident)
                self._use_occ(target, ident, b)
            case A.Index(obj=obj, index=index):
                ot = resolve(self.expr(obj), self.subst)
                if isinstance(ot, (T.TableT, T.ColumnT)):
                    self.table_index_assign(target, ot, obj, index, vt)
                elif isinstance(ot, ListT):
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
                elif isinstance(ot, T.TableT):
                    self.column_assign(target, ot, name, vt)
                elif isinstance(ot, RecordT):
                    ft = dict(ot.fields).get(name)
                    if isinstance(obj, A.Name) and self.lookup(obj.ident).row_copy:
                        self.error(
                            target,
                            f"{obj.ident} is a copy of a table row, so this write would be lost",
                            hint=f"t[i].{name} = ..., or a whole column at once, t.{name} = t.{name} * 2",
                        )
                    elif ft is None:
                        self.error(target, f"record has no field {name!r}")
                    else:
                        self.expect(target, vt, ft, name)
                else:
                    self.error(target, f"cannot assign into {self.pretty(ot)}")

    def zero_for(self, target, value, vt: T.Type) -> T.Type:
        """The type a value is assigned as. A 0 takes the target's unit,
        which means reading the target once before it is judged, so what
        that reading reported is dropped."""
        if vt != NUM or _literal_value(value) != 0:
            return vt
        diags, occs = len(self.result.diags), len(self.result.occs)
        held = T.widen(resolve(self.expr(target), self.subst))
        del self.result.diags[diags:], self.result.occs[occs:]
        return held if isinstance(held, T.QuantityT) else vt

    def table_index_assign(self, target, ot, obj, index, vt) -> None:
        """`t[i] = row` and `t.x[i] = v` write into the table. A column
        held by any other name shares nothing, so there the write is
        refused rather than lost."""
        self.expect(index, self.expr(index), NUM, "table index")
        if isinstance(ot, T.TableT):
            self.expect(target, vt, ot.elem, "table row")
            return
        owner = self.result.node_types.get(id(obj.obj)) if isinstance(obj, A.Attr) else None
        if not isinstance(resolve(owner, self.subst) if owner else None, T.TableT):
            self.error(target, "a column cannot be written to", hint="t.x[i] = v writes into the table")
            return
        self.expect(target, vt, ot.elem, "table value")

    def column_assign(self, target, ot, name: str, vt) -> None:
        ft = self.column_field(target, ot, name)
        if ft is None:
            return
        held = resolve(vt, self.subst)
        if not isinstance(held, (T.ColumnT, ListT, Var)):
            self.error(
                target, f"{name} wants a column or a list, got {self.pretty(held)}",
                hint=f"t[i].{name} = v for one row",
            )
        elif not isinstance(held, Var) and not assignable(held.elem, ft, self.subst):
            self.error(target, f"{name} wants {self.pretty(T.ColumnT(ft))}, got {self.pretty(held)}")

    def column_field(self, node, ot, name: str):
        """The type of one field of a table's rows, or None once the
        mistake is reported."""
        row = resolve(ot.elem, self.subst)
        if isinstance(row, Var):
            return Var()
        ft = dict(row.fields).get(name) if isinstance(row, RecordT) else None
        if ft is None:
            have = ", ".join(n for n, _ in row.fields) if isinstance(row, RecordT) else "none known"
            method = lookup(ot, name) is not None
            self.error(
                node, f"table has no column {name!r}",
                hint=f"{name} is a method, so write t.{name}(...)" if method else f"columns: {have}",
            )
        return ft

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
        """`expected` is the type a hole in this position would have to be,
        so it is dropped for any subtree that holds no hole."""
        if expected is not None and id(node) not in self.hole_ids:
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
                lt, rt = self.lend_unit(op, left, lt, rt), self.lend_unit(op, right, rt, lt)
                return self.binary(node, op, lt, rt)
            case A.Call(fn=fn, args=args, named=named):
                return self.call(node, fn, args, named)
            case A.Method(obj=obj, name=name, args=args, named=named):
                return self.method(node, obj, name, args, named)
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

    def lend_unit(self, op: str, node, t: T.Type, peer: T.Type) -> T.Type:
        """The type of one side of an operator. A written-out 0 takes the
        other side's unit, and so does any number in a where constraint,
        whose unit is written just before it."""
        if t != NUM or op not in UNIT_SHARING:
            return t
        value = _literal_value(node)
        if value is _NO_LITERAL or (value != 0 and not self.in_constraint):
            return t
        peer = peer.inner if isinstance(peer, OptT) else T.widen(peer)
        peer = T.widen(peer.elem if isinstance(peer, T.ColumnT) else peer)
        return peer if isinstance(peer, T.QuantityT) else t

    def name_expr(self, node, ident: str) -> T.Type:
        b = self.lookup(ident)
        if b is not None:
            self._use_occ(node, ident, b)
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

    def as_expr(self, node, inner, ann, optional: bool) -> T.Type:
        held = resolve(self.expr(inner), self.subst)
        t = self.resolve_ann(ann, node)
        if isinstance(t, Var):
            return t
        clash = _unit_clash(held, t)
        if clash is not None:
            have, want = clash
            return self.error(
                node, f"as does not convert {self.pretty(have)} to {self.pretty(want)}",
                hint=_conversion_hint(have, want),
            )
        # A unit is gone by run time, so an open one converts nothing.
        if T.contains_tvar(t) and not isinstance(t, T.QuantityT):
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
        if isinstance(ot, T.TableT):
            ft = self.column_field(node, ot, name)
            if ft is None:
                return Var()
            # A constraint judges values going in. What comes out is a num
            # that arithmetic and sum() can take.
            column = T.ColumnT(ft.base if isinstance(ft, T.RefinedT) else ft)
            self.field_occ(node, name, column)
            return column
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
            if _num_dist(vt) or isinstance(vt, Var):
                return vt if not isinstance(vt, Var) else NUM
            if isinstance(vt, T.ColumnT) and (
                T.numeric(T.widen(vt.elem)) or vt.elem == DUR
            ):
                return vt
            return self.error(node, f"cannot negate {self.pretty(vt)}")
        if op == "~":
            if T.widen(vt) == NUM or isinstance(vt, Var):
                return NUM
            return self.error(node, f"~ flips the bits of a number, got {self.pretty(vt)}")
        if vt == BOOL or isinstance(vt, Var):
            return BOOL
        if vt in (DistT(BOOL), T.ColumnT(BOOL)):
            return vt
        return self.error(node, f"'not' wants a bool, got {self.pretty(vt)}")

    def binary(self, node, op: str, lt: T.Type, rt: T.Type) -> T.Type:
        if isinstance(lt, Var) or isinstance(rt, Var):
            return Var()
        if op == "??":
            return self.coalesce_t(node, lt, rt)
        lt, rt = T.widen(lt), T.widen(rt)
        if isinstance(lt, T.ColumnT) or isinstance(rt, T.ColumnT):
            return self.column_binary(node, op, lt, rt)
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
        return self.comparison(node, op, lt, rt)

    def comparison(self, node, op: str, lt: T.Type, rt: T.Type) -> T.Type:
        if op in ("==", "!="):
            return self.equality(node, lt, rt)
        if op in ("<", "<=", ">", ">="):
            return self.ordering(node, lt, rt)
        return self.error(node, f"unknown operator {op!r}")

    def column_binary(self, node, op: str, lt: T.Type, rt: T.Type) -> T.Type:
        """The operator typed on one value from each side, and the answer
        a column of those."""
        if op == "in" and not isinstance(lt, T.ColumnT):
            self.expect(node, lt, rt.elem, "'in'")
            return BOOL
        if op not in COLUMN_OPS:
            return self.error(node, f"{op} does not work on a column")
        if isinstance(lt, ListT) or isinstance(rt, ListT):
            return self.error(
                node, f"cannot {op} {self.pretty(lt)} and {self.pretty(rt)}",
                hint="Column(xs) makes a list a column, t.x.list() makes a column a list",
            )
        if op in ("and", "or") and not isinstance(lt, T.ColumnT):
            # A lone bool can settle the answer before the right side runs,
            # and the answer would then be one bool and not a column.
            return self.error(
                node, f"{op} wants its column on the left, got {self.pretty(lt)}",
                hint=f"t.ok {op} flag",
            )
        left = lt.elem if isinstance(lt, T.ColumnT) else lt
        right = rt.elem if isinstance(rt, T.ColumnT) else rt
        return T.ColumnT(resolve(self.binary(node, op, left, right), self.subst))

    def estimate(self, node, lt, rt) -> T.Type:
        if lt == NUM and rt == NUM:
            return DistT(NUM)
        return self.error(
            node,
            f"'to' wants two numbers, got {self.pretty(lt)} and {self.pretty(rt)}",
            hint="10 to 100",
        )

    def near_op(self, node, left, right, within) -> T.Type:
        lt, rt = (T.widen(resolve(self.expr(side), self.subst)) for side in (left, right))
        if isinstance(lt, Var) or isinstance(rt, Var):
            if within is not None:
                self.expr(within)
            return Var()
        if isinstance(lt, T.ColumnT) or isinstance(rt, T.ColumnT):
            sides = {T.widen(t.elem if isinstance(t, T.ColumnT) else t) for t in (lt, rt)}
            if within is not None and not self.bare_tolerance(within, *sides):
                sides.add(T.widen(self.expr(within)))
            if len(sides) > 1 or not all(T.numeric(t) or t == DUR for t in sides):
                return self.error(node, f"near cannot compare {self.pretty(lt)} and {self.pretty(rt)}")
            return T.ColumnT(BOOL)
        lp, rp, lifted = _lift(lt, rt)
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
        kind = DUR if (lp == DUR and rp == DUR) else lp if T.numeric(lp) else NUM
        self.expect(left, lp, kind, "near")
        self.expect(right, rp, kind, "near")
        if within is not None and not self.bare_tolerance(within, kind):
            self.expect(within, self.expr(within), kind, "near's within")
        return DistT(BOOL) if lifted else BOOL

    def bare_tolerance(self, within, *sides) -> bool:
        """A number written out after `within` is in the unit of the two
        things compared, which are on the same line."""
        return _literal_value(within) is not _NO_LITERAL and any(
            isinstance(t, T.QuantityT) for t in sides
        ) and self.expr(within) == NUM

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
        if _num_dist(lt) and _num_dist(rt):
            return self.number_arith(node, op, lt, rt)
        if lt == STR and rt == STR and op == "+":
            return STR
        if (
            isinstance(lt, ListT) and isinstance(rt, ListT) and op == "+"
            and self._agree(rt.elem, lt.elem)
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
            if T.numeric(lt) or T.numeric(rt):
                return self.error(
                    node, f"cannot {op} {self.pretty(lt)} and {self.pretty(rt)}",
                    hint="d / 1s is a duration as a plain number of seconds",
                )
        hint = None
        if isinstance(lt, OptT) or isinstance(rt, OptT):
            hint = "give the optional a default first, x ?? 0"
        return self.error(node, f"cannot {op} {self.pretty(lt)} and {self.pretty(rt)}", hint)

    def number_arith(self, node, op: str, lt, rt) -> T.Type:
        left, right, lifted = _lift(lt, rt)
        if op in ("*", "/"):
            out = T.multiply(left, right, 1 if op == "*" else -1)
        elif assignable(left, right, self.subst):
            out = resolve(left, self.subst)
        else:
            return self.unit_error(node, op, lt, rt)
        return DistT(out) if lifted else out

    def unit_error(self, node, op: str, lt, rt) -> T.Type:
        left, right, _ = _lift(lt, rt)
        unit = right if left == NUM else left
        bare = NUM in (left, right)
        return self.error(
            node, f"cannot {op} {self.pretty(lt)} and {self.pretty(rt)}",
            hint=f"give the bare number its unit, x as {self.pretty(unit)}" if bare
            else _conversion_hint(right, left),
        )

    def is_missing(self, t: T.Type) -> bool:
        """The literal `missing`, or an optional nothing has been assigned
        to yet, which is the same thing."""
        t = resolve(t, self.subst)
        if t == MISSING:
            return True
        return isinstance(t, OptT) and isinstance(resolve(t.inner, self.subst), Var)

    def equality(self, node, lt, rt) -> T.Type:
        lp, rp, lifted = _lift(lt, rt)
        if lifted:
            if MISSING in (lp, rp):
                return self.error(node, "cannot compare a distribution with missing")
            if self._agree(lp, rp):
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
        if self._agree(lt, rt):
            return BOOL
        return self.error(node, f"cannot compare {self.pretty(lt)} and {self.pretty(rt)}")

    def ordering(self, node, lt, rt) -> T.Type:
        if _num_dist(lt) and _num_dist(rt):
            left, right, lifted = _lift(lt, rt)
            if not assignable(left, right, self.subst):
                return self.unit_error(node, node.op, lt, rt)
            return DistT(BOOL) if lifted else BOOL
        if lt == rt and isinstance(lt, T.TupleT):
            return BOOL if orderable(lt) else self.error(
                node, f"{self.pretty(lt)} has no order, so it cannot be compared"
            )
        if lt == rt and (lt in (STR, DUR) or isinstance(lt, T.TVar)):
            return BOOL if orderable(lt) else self.error(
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
            keyable(self, node, key, "map key" if isinstance(rt, T.MapT) else "set element")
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
        keyable(self, node, key, "map key")
        return T.MapT(key, self.resolve_ann(t.value, node))

    def ann_set(self, t, node) -> T.Type:
        elem = self.resolve_ann(t.elem, node)
        keyable(self, node, elem, "set element")
        return T.SetT(elem)

    def ann_table(self, t, node) -> T.Type:
        row = self.resolve_ann(t.elem, node)
        if not isinstance(row, (RecordT, T.TVar, Var)):
            return self.error(
                node, f"a table's rows must be records, got {self.pretty(row)}",
                hint=f"{self.pretty(row)}[] is a list of them",
            )
        return T.TableT(row)

    def map_key(self, node, ot, index) -> None:
        self.expect(index, self.expr(index), ot.key, "map key")
        keyable(self, node, ot.key, "map key")

    def index(self, node, obj, index) -> T.Type:
        ot = T.widen(resolve(self.expr(obj), self.subst))
        if ot == JSONT:
            return self.error(
                node, "Json cannot be indexed until it is converted",
                hint="raw as Receipt, or let value, issues = raw as Receipt",
            )
        if isinstance(ot, (T.TableT, T.ColumnT)):
            it = resolve(self.expr(index), self.subst)
            if it in (T.ColumnT(BOOL), T.ColumnT(NUM)):
                return ot
            self.expect(index, it, NUM, "table index" if isinstance(ot, T.TableT) else "column index")
            return ot.elem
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
        if isinstance(ot, (ListT, T.TableT, T.ColumnT)) or ot == STR:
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

    def apply(self, node, ft: T.Type, args, named) -> T.Type:
        """Check a call against an already-known callable type."""
        if isinstance(ft, Var):
            for a in args:
                self.expr(a)
            return Var()
        if not isinstance(ft, FnT):
            return self.error(node, f"{self.pretty(ft)} is not callable")
        if named and not ft.names:
            self.error(node, "this function's parameters have no names here")
        assigned: dict = {}
        total = len(ft.params)
        if len(args) > total:
            # A pipe puts one argument there that the author did not
            # write, so the count they see is one short of this one.
            counting = ", counting the piped value" if getattr(node, "piped", "") else ""
            return self.error(
                node,
                f"this function wants at most {total} arguments,"
                f" got {len(args)}{counting}",
            )
        assigned.update(enumerate(args))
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
            at = self.expr(a, ft.params[i])
            want = resolve(ft.params[i], self.subst)
            if isinstance(want, Var) and want.bound == "lit" and isinstance(a, A.Str):
                at = T.lit(a.value)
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
            if v.bound == "lit":
                if not (isinstance(got, (T.LitT, Var)) or getattr(got, "bound", "") == "lit"):
                    self.error(
                        node, f"{v.tyvar} wants one written-out string, got {self.pretty(got)}"
                    )
            elif not orderable(got):
                self.error(
                    node,
                    f"{v.tyvar} must have an order, and {self.pretty(got)} has none",
                )

    def method(self, node, obj, name, args, named) -> T.Type:
        # The raw type is what a parameter is judged against. Widening a
        # literal would refuse a call that a literal union accepts.
        raw = resolve(self.expr(obj), self.subst)
        ot = T.widen(raw)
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
        found = check_method(self, node, ot, name, args, named)
        if found is None:
            for a in args:
                self.expr(a)
            hint = "raw as Receipt, or let value, issues = raw as Receipt" if ot == JSONT else None
            return self.error(node, f"{self.pretty(ot)} has no method {name!r}", hint=hint)
        return found


# Each annotation shape, keyed on its constructor. A shape not listed
# here resolves to itself, because it holds no name to substitute.
ANNOTATIONS = {
    T.NamedT: Checker.ann_named,
    T.AppT: Checker.ann_app,
    T.QuantityT: Checker.ann_quantity,
    T.AndT: Checker.ann_and,
    T.RefinedT: Checker.ann_refined,
    RecordT: Checker.ann_record,
    ListT: lambda self, t, node: ListT(self.resolve_ann(t.elem, node)),
    StreamT: lambda self, t, node: StreamT(self.resolve_ann(t.elem, node)),
    DistT: lambda self, t, node: DistT(self.resolve_ann(t.payload, node)),
    OptT: lambda self, t, node: OptT(self.resolve_ann(t.inner, node)),
    T.MapT: Checker.ann_map,
    T.SetT: Checker.ann_set,
    T.TableT: Checker.ann_table,
    T.ColumnT: lambda self, t, node: T.ColumnT(self.resolve_ann(t.elem, node)),
    FnT: lambda self, t, node: FnT(
        tuple(self.resolve_ann(p, node) for p in t.params),
        self.resolve_ann(t.ret, node),
    ),
}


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

