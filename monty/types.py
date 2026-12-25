"""Type values for the checker. Structural records, media subtyping,
unification only for generic builtin instantiation and empty lists.
Schema types (literal unions, where constraints, defaults, Json) let a
type double as the validator that as, as? and validate run."""

from dataclasses import dataclass, field, replace

from . import ast as A
from .values import pretty


class Type:
    pass


@dataclass(frozen=True)
class Prim(Type):
    name: str  # num str bool dur nil missing


NUM = Prim("num")
STR = Prim("str")
BOOL = Prim("bool")
DUR = Prim("dur")
NIL = Prim("nil")
MISSING = Prim("missing")
VIEW = Prim("View")
JSONT = Prim("Json")


@dataclass(frozen=True)
class Opaque(Type):
    """A nominal type with no structure the language can see: a handle.
    The media types are instances, and so is a package's native type."""

    name: str


IMAGE = Opaque("Image")
REGION = Opaque("Region")
AUDIO = Opaque("Audio")
TRANSCRIPT = Opaque("Transcript")
VIDEO = Opaque("Video")
CLIP = Opaque("Clip")
COLOUR = Opaque("Colour")
PTR = Opaque("ptr")
CELL = Opaque("cell")
SOCKET = Opaque("Socket")

SUPERTYPE = {REGION: IMAGE, CLIP: VIDEO}


@dataclass(frozen=True)
class ListT(Type):
    elem: Type


@dataclass(frozen=True)
class StreamT(Type):
    """A lazy, single-use sequence. for pulls one element at a time."""

    elem: Type


@dataclass(frozen=True)
class MapT(Type):
    """Keys to values, mutable, in insertion order. The key needs an
    order, which is the same set of types monty can hash."""

    key: Type
    value: Type


@dataclass(frozen=True)
class SetT(Type):
    """Membership, mutable, in insertion order. Same rule on the element
    as a map has on its key."""

    elem: Type


@dataclass(frozen=True)
class TableT(Type):
    """Rows of one record type stored a field at a time, mutable. Reading a
    field off the table gives that field of every row, as a Column."""

    elem: Type


@dataclass(frozen=True)
class ColumnT(Type):
    """One field of every row. Its operators work a value at a time, which
    is why it is not a list: + joins two lists and adds two columns."""

    elem: Type


@dataclass(frozen=True)
class QuantityT(Type):
    """A number with a unit, num[m/s]. The unit is a claim the checker
    keeps and the value at run time is an ordinary num. An atom is a unit's
    name, or a type parameter standing for a whole unit."""

    factors: tuple  # ((atom, exponent), ...), no exponent of 0


@dataclass(frozen=True)
class TupleT(Type):
    """A fixed number of positions, each with its own type. A list is one
    type repeated and a record names its parts, so this is what is left
    for a coordinate: two numbers whose meaning is their position."""

    parts: tuple


@dataclass(frozen=True)
class DistT(Type):
    payload: Type


@dataclass(frozen=True)
class OptT(Type):
    inner: Type


@dataclass(frozen=True)
class FnT(Type):
    params: tuple
    ret: Type
    tyvars: tuple = ()  # names quantified over params and ret
    bounds: tuple = ()  # ((tyvar name, bound name), ...) for the bounded ones
    # Display and call-site metadata; two fn types with the same shape
    # are the same type whatever the parameters are called.
    names: tuple = field(default=(), compare=False)
    min_args: int | None = field(default=None, compare=False)

    @property
    def required(self) -> int:
        return len(self.params) if self.min_args is None else self.min_args


@dataclass(frozen=True)
class RecordT(Type):
    fields: tuple  # ((name, Type), ...) sorted by name
    defaults: tuple = ()  # ((name, literal value), ...) sorted by name


def record(fields: dict, defaults: dict | tuple | None = None) -> RecordT:
    """Defaults arrive either as a dict or as the sorted pairs a RecordT
    already holds, so one record can be rebuilt from another."""
    pairs = (defaults or {}).items() if isinstance(defaults, dict) else (defaults or ())
    return RecordT(tuple(sorted(fields.items())), tuple(sorted(pairs)))


@dataclass(frozen=True)
class LitT(Type):
    """A single literal value as a type, "USD" or 3 or true."""

    value: object
    kind: str  # num str bool


def lit(value) -> LitT:
    if isinstance(value, bool):
        return LitT(value, "bool")
    # bool is an int in Python, so it has to be asked about first.
    if isinstance(value, (int, float)):
        return LitT(value, "num")
    return LitT(value, "str")


LIT_BASE = {"num": NUM, "str": STR, "bool": BOOL}


@dataclass(frozen=True)
class UnionT(Type):
    """A choice of literals, "USD" or "AUD" or "EUR". One kind throughout."""

    members: tuple  # of LitT

    @property
    def base(self) -> Type:
        return LIT_BASE[self.members[0].kind]


@dataclass(frozen=True, eq=False)
class RefinedT(Type):
    """A base type narrowed by a predicate over `it`, num where it >= 0.
    Compared by identity; a type declaration shares one object."""

    base: Type
    pred: object  # ast expression over `it` and sibling record fields

    @property
    def label(self) -> str:
        from .format import Formatter  # the formatter prints these types

        return Formatter("").expression(self.pred)


@dataclass(frozen=True)
class TVar(Type):
    """A declared type parameter, opaque inside its function's body. A
    bound is the one thing the body may assume about it."""

    name: str
    # Two parameters of the same name are the same parameter, so the bound
    # stays out of equality.
    bound: str = field(default="", compare=False)


@dataclass(frozen=True)
class NamedT(Type):
    """An unresolved reference to a declared type name."""

    name: str
    line: int = field(default=0, compare=False)
    col: int = field(default=0, compare=False)


@dataclass(frozen=True)
class AppT(Type):
    """An unresolved application of a generic alias, Pair[num]."""

    name: str
    args: tuple
    line: int = field(default=0, compare=False)
    col: int = field(default=0, compare=False)


@dataclass(frozen=True)
class AliasScheme(Type):
    """A generic type alias, type Pair[T] = ...; body holds TVars."""

    tyvars: tuple  # names
    body: Type


@dataclass(frozen=True)
class AndT(Type):
    """Unresolved record composition, Receipt & {seen: dur}."""

    left: Type
    right: Type


def widen(t: Type) -> Type:
    """The base a schema type narrows: refinements, unions and literals
    all read as their underlying primitive in ordinary expressions."""
    while isinstance(t, RefinedT):
        t = t.base
    if isinstance(t, UnionT):
        return t.base
    if isinstance(t, LitT):
        return LIT_BASE[t.kind]
    return t


# How one attribute carries its types: on its own, as a sequence of them,
# or as the (name, type) pairs a record's fields are written in.
_ONE = (lambda v: (v,), lambda v, mapped: mapped[0])
_SEQ = (lambda v: tuple(v), lambda v, mapped: mapped)
_PAIRS = (
    lambda v: tuple(t for _, t in v),
    lambda v, mapped: tuple(zip((n for n, _ in v), mapped)),
)

#: Each compound type's type-bearing attributes, in the order written.
#: Anything absent holds no type, so it is a leaf.
_PARTS = {
    ListT: (("elem", _ONE),),
    StreamT: (("elem", _ONE),),
    SetT: (("elem", _ONE),),
    TableT: (("elem", _ONE),),
    ColumnT: (("elem", _ONE),),
    MapT: (("key", _ONE), ("value", _ONE)),
    DistT: (("payload", _ONE),),
    OptT: (("inner", _ONE),),
    FnT: (("params", _SEQ), ("ret", _ONE)),
    RecordT: (("fields", _PAIRS),),
    TupleT: (("parts", _SEQ),),
    RefinedT: (("base", _ONE),),
}


def quantity(factors) -> Type:
    """The number type with these (atom, exponent) factors multiplied out.
    Factors that cancel leave a plain num."""
    powers: dict = {}
    for atom, power in factors:
        powers[atom] = powers.get(atom, 0) + power
    kept = [(atom, power) for atom, power in powers.items() if power]
    return QuantityT(tuple(sorted(kept, key=lambda f: _atom_name(f[0])))) if kept else NUM


def _atom_name(atom) -> str:
    return f"?{atom.id}" if isinstance(atom, Var) else getattr(atom, "name", atom)


def numeric(t: Type) -> bool:
    """A number, with a unit or without one."""
    return t == NUM or isinstance(t, QuantityT)


def _factors(t: Type) -> tuple:
    return t.factors if isinstance(t, QuantityT) else ()


def multiply(left: Type, right: Type, power: int = 1) -> Type:
    """The type of left * right, or of left / right when power is -1."""
    return quantity([*_factors(left), *((a, p * power) for a, p in _factors(right))])


def _map_quantity(t: QuantityT, f) -> Type:
    factors = []
    for atom, power in t.factors:
        got = f(atom) if isinstance(atom, Type) else atom
        if numeric(got):
            factors.extend((a, p * power) for a, p in _factors(got))
        else:
            factors.append((got, power))
    return quantity(factors)


def _same_unit(src: Type, dst: Type, subst: dict) -> bool:
    """Whether two number types agree, solving for one open unit if there
    is one. num[U] against num[m/s] says U is m/s."""
    ratio = _factors(multiply(src, dst, -1))
    if not ratio:
        return True
    for atom, power in ratio:
        if isinstance(atom, Var) and all(p % power == 0 for _, p in ratio):
            subst[atom.id] = quantity(
                (a, -p // power) for a, p in ratio if a is not atom
            )
            return True
    return False


def _inner_types(t: Type) -> tuple:
    """The types a compound type holds, in the order they were written.
    A type with nothing inside it gives back nothing."""
    if isinstance(t, QuantityT):
        return tuple(atom for atom, _ in t.factors if isinstance(atom, Type))
    held: list = []
    for attr, (read, _) in _PARTS.get(type(t), ()):
        held.extend(read(getattr(t, attr)))
    return tuple(held)


def _map_inner(t: Type, f) -> Type:
    """Rebuild a compound type with f applied to every type it holds.
    Anything with nothing inside it comes back as it is."""
    if isinstance(t, QuantityT):
        return _map_quantity(t, f)
    parts = _PARTS.get(type(t))
    if parts is None:
        return t
    rebuilt = {}
    for attr, (read, write) in parts:
        value = getattr(t, attr)
        rebuilt[attr] = write(value, tuple(f(x) for x in read(value)))
    return replace(t, **rebuilt)


def type_refs(t: Type):
    """Yield the declared-type names a type expression mentions."""
    if isinstance(t, NamedT):
        yield t.name
    elif isinstance(t, AppT):
        yield t.name
        for a in t.args:
            yield from type_refs(a)
    elif isinstance(t, AndT):
        yield from type_refs(t.left)
        yield from type_refs(t.right)
    else:
        for inner in _inner_types(t):
            yield from type_refs(inner)


def merge_records(left: Type, right: Type) -> RecordT:
    """CUE-style unification for `&`. Shared fields must agree, or both
    refine one base, in which case both constraints apply."""
    if not isinstance(left, RecordT) or not isinstance(right, RecordT):
        # ValueError is this module's signal for "malformed type expression";
        # the checker and interpreter translate it into a MontyError.
        raise ValueError(  # noqa: TRY004
            f"& composes records, got {pretty_type(left)} and {pretty_type(right)}"
        )
    fields = dict(left.fields)
    for name, rf in right.fields:
        lf = fields.get(name)
        if lf is None or lf == rf:
            fields[name] = rf
        elif widen(lf) == widen(rf) and (isinstance(lf, RefinedT) or isinstance(rf, RefinedT)):
            fields[name] = _combine_refined(lf, rf)
        else:
            raise ValueError(
                f"field {name!r} is {pretty_type(lf)} on one side of & "
                f"and {pretty_type(rf)} on the other"
            )
    defaults = dict(left.defaults)
    defaults.update(dict(right.defaults))
    return record(fields, defaults)


def _combine_refined(lf: Type, rf: Type) -> Type:
    preds = []
    base = widen(lf)
    for side in (lf, rf):
        if isinstance(side, RefinedT):
            preds.append(side.pred)
    combined = preds[0]
    for pred in preds[1:]:
        combined = A.Binary("and", combined, pred)
    return RefinedT(base, combined)


def substitute(t: Type, mapping: dict) -> Type:
    """Replace TVars by name. The engine behind generic instantiation
    and alias application."""
    if isinstance(t, TVar):
        return mapping.get(t.name, t)
    if isinstance(t, FnT):
        # A function quantifies over its own type parameters, so a name it
        # declares shadows the same name coming in from outside.
        mapping = {k: v for k, v in mapping.items() if k not in t.tyvars}
    return _map_inner(t, lambda inner: substitute(inner, mapping))


def instantiate(t: Type) -> Type:
    """A fresh copy of a generic function type, its type parameters
    replaced by unification variables. Rank-1: happens at every mention."""
    if not isinstance(t, FnT) or not t.tyvars:
        return t
    bounds = dict(t.bounds)
    mapping = {n: Var(bound=bounds.get(n, ""), tyvar=n) for n in t.tyvars}
    return FnT(
        tuple(substitute(p, mapping) for p in t.params),
        substitute(t.ret, mapping),
        (), (), t.names, t.min_args,
    )


def contains_tvar(t: Type) -> bool:
    if isinstance(t, TVar):
        return True
    return any(contains_tvar(inner) for inner in _inner_types(t))


def tyvar_source(tyvars: tuple, bounds: tuple = ()) -> str:
    """[T, U: ord] as it is written, or "" when there are none."""
    if not tyvars:
        return ""
    b = dict(bounds)
    return "[" + ", ".join(f"{n}: {b[n]}" if n in b else n for n in tyvars) + "]"


def bounded_vars(t: Type, found: dict) -> dict:
    """Every bounded unification variable inside t, keyed by id. A call
    site pins these down, so the bound is judged on what it pinned."""
    if isinstance(t, Var):
        if t.bound:
            found[t.id] = t
    else:
        for inner in _inner_types(t):
            bounded_vars(inner, found)
    return found


def resolve_named(t: Type, names: dict, tyvars: dict | None = None) -> Type:
    """Substitute declared type names and merge & compositions. Raises
    ValueError on an unknown name or an impossible &."""
    if isinstance(t, NamedT):
        return _resolve_name(t, names, tyvars)
    if isinstance(t, AppT):
        return _resolve_application(t, names, tyvars)
    if isinstance(t, AndT):
        return merge_records(
            resolve_named(t.left, names, tyvars), resolve_named(t.right, names, tyvars)
        )
    return _map_inner(t, lambda inner: resolve_named(inner, names, tyvars))


def _resolve_name(t: NamedT, names: dict, tyvars: dict | None) -> Type:
    if tyvars and t.name in tyvars:
        return tyvars[t.name]
    target = names.get(t.name)
    if target is None:
        raise ValueError(f"unknown type {t.name!r}")
    if isinstance(target, AliasScheme):
        count = len(target.tyvars)
        raise ValueError(  # noqa: TRY004
            f"{t.name} wants {count} type argument{'s' if count != 1 else ''}, "
            f"as in {t.name}[{', '.join('num' for _ in target.tyvars)}]"
        )
    return target


def _resolve_application(t: AppT, names: dict, tyvars: dict | None) -> Type:
    target = names.get(t.name)
    if target is None:
        raise ValueError(f"unknown type {t.name!r}")
    if not isinstance(target, AliasScheme):
        raise ValueError(f"{t.name} is not generic and takes no type arguments")  # noqa: TRY004
    if len(t.args) != len(target.tyvars):
        raise ValueError(
            f"{t.name} wants {len(target.tyvars)} type arguments, got {len(t.args)}"
        )
    args = tuple(resolve_named(a, names, tyvars) for a in t.args)
    return substitute(target.body, dict(zip(target.tyvars, args)))


_var_counter = [0]


@dataclass(eq=False)
class Var(Type):
    id: int = field(default_factory=lambda: _var_counter.__setitem__(0, _var_counter[0] + 1) or _var_counter[0])
    # What the type parameter it came from demanded, and what it was
    # called there, so a failed bound can name it. Identity is the id.
    bound: str = field(default="", compare=False)
    tyvar: str = field(default="", compare=False)


# The types `<` accepts, which is what sorting, min and max and a map key
# need. A type variable is still open, so it passes and the unifier
# decides later.
ORDERABLE = (NUM, STR, DUR)


def orderable(t: Type) -> bool:
    if isinstance(t, TVar):
        return t.bound == "ord"
    # A tuple compares position by position, so it has an order exactly
    # when every position does. That is what makes it a map key.
    if isinstance(t, TupleT):
        return all(orderable(part) for part in t.parts)
    return isinstance(t, (Var, QuantityT)) or t in ORDERABLE


def resolve(t: Type, subst: dict) -> Type:
    while isinstance(t, Var) and t.id in subst:
        t = subst[t.id]
    if isinstance(t, RefinedT):
        # Rebuilding it would rebind the predicate against a base it was
        # not written for. A refinement is compared by identity.
        return t
    return _map_inner(t, lambda inner: resolve(inner, subst))


def assignable(src: Type, dst: Type, subst: dict) -> bool:
    """Can a src value flow into a dst slot? Unifies vars as it goes."""
    src, dst = resolve(src, subst), resolve(dst, subst)
    if isinstance(dst, Var):
        if isinstance(src, Var) and src.id == dst.id:
            return True
        subst[dst.id] = src
        return True
    if isinstance(src, Var):
        if isinstance(dst, Var) and src.id == dst.id:
            return True
        subst[src.id] = dst
        return True
    if src == dst:
        return True
    if isinstance(dst, OptT):
        if isinstance(src, OptT):
            return assignable(src.inner, dst.inner, subst)
        return src == MISSING or assignable(src, dst.inner, subst)
    if isinstance(dst, RefinedT):
        return False
    if isinstance(src, RefinedT):
        return assignable(src.base, dst, subst)
    if numeric(src) and numeric(dst):
        return _same_unit(src, dst, subst)
    if isinstance(src, (LitT, UnionT)):
        return _schema_assignable(src, dst, subst)
    return _shape_assignable(src, dst, subst)


def _schema_assignable(src: Type, dst: Type, subst: dict) -> bool:
    """A literal or a union of them. Either it lands inside the target
    set, or it flows in as the primitive it narrows."""
    if isinstance(src, LitT):
        if isinstance(dst, LitT):
            return src == dst
        if isinstance(dst, UnionT):
            return src in dst.members
        return assignable(LIT_BASE[src.kind], dst, subst)
    if isinstance(dst, UnionT):
        return all(m in dst.members for m in src.members)
    return assignable(src.base, dst, subst)


# The one type each immutable container holds.
_COVARIANT_ELEM = {StreamT: "elem", DistT: "payload", ColumnT: "elem"}


def _invariant(left: Type, right: Type, subst: dict) -> bool:
    """Unify two mutable positions only when values can flow both ways."""
    trial = dict(subst)
    if not assignable(left, right, trial) or not assignable(right, left, trial):
        return False
    subst.clear()
    subst.update(trial)
    return True


def _shape_assignable(src: Type, dst: Type, subst: dict) -> bool:
    """Two types of the same shape. Nothing here crosses constructors,
    the media hierarchy aside."""
    if isinstance(src, Opaque) and isinstance(dst, Opaque):
        return SUPERTYPE.get(src) == dst
    if type(src) is not type(dst):
        return False
    held = _COVARIANT_ELEM.get(type(src))
    if held is not None:
        return assignable(getattr(src, held), getattr(dst, held), subst)
    if isinstance(src, (ListT, SetT, TableT)):
        return _invariant(src.elem, dst.elem, subst)
    if isinstance(src, MapT):
        return _invariant(src.key, dst.key, subst) and _invariant(src.value, dst.value, subst)
    if isinstance(src, RecordT):
        source_fields = dict(src.fields)
        if any(name not in source_fields for name, _ in dst.fields):
            return False
        return all(
            _invariant(source_fields[name], wanted, subst) for name, wanted in dst.fields
        )
    if isinstance(src, TupleT):
        if len(src.parts) != len(dst.parts):
            return False
        return all(assignable(s, d, subst) for s, d in zip(src.parts, dst.parts))
    if isinstance(src, FnT):
        if len(src.params) != len(dst.params):
            return False
        # Parameters go the other way: a function may accept more than the
        # slot will ever send it, and no less.
        return all(
            assignable(dp, sp, subst) for sp, dp in zip(src.params, dst.params)
        ) and assignable(src.ret, dst.ret, subst)
    return False


def pretty_type(t: Type, subst: dict | None = None, names: dict | None = None) -> str:
    """Render a type. names maps resolved alias targets back to their
    declared names, so a hover says Order instead of the whole record."""
    if subst is not None:
        t = resolve(t, subst)
    if names and not isinstance(t, (Prim, Opaque, Var)):
        try:
            name = names.get(t)
        except TypeError:
            name = None
        if name:
            return name
    render = _RENDER.get(type(t))
    return render(t, subst, names) if render else str(t)


# A suffix binds to the whole of what precedes it, so these three need
# brackets before one: fn() -> num[] would otherwise read as the return.
_NEEDS_BRACKETS = (FnT, UnionT, RefinedT)


def _atom(t: Type, subst, names) -> str:
    text = pretty_type(t, subst, names)
    return f"({text})" if isinstance(t, _NEEDS_BRACKETS) else text


def _r_name(t, subst, names) -> str:
    return t.name


def _r_list(t: ListT, subst, names) -> str:
    return f"{_atom(t.elem, subst, names)}[]"


def _r_dist(t: DistT, subst, names) -> str:
    return f"Dist[{pretty_type(t.payload, subst, names)}]"


def _r_stream(t: StreamT, subst, names) -> str:
    return f"Stream[{pretty_type(t.elem, subst, names)}]"


def _r_map(t: MapT, subst, names) -> str:
    return f"Map[{pretty_type(t.key, subst, names)}, {pretty_type(t.value, subst, names)}]"


def _r_set(t: SetT, subst, names) -> str:
    return f"Set[{pretty_type(t.elem, subst, names)}]"


def _r_table(t: TableT, subst, names) -> str:
    return f"Table[{pretty_type(t.elem, subst, names)}]"


def _r_column(t: ColumnT, subst, names) -> str:
    return f"Column[{pretty_type(t.elem, subst, names)}]"


def _r_quantity(t: QuantityT, subst, names) -> str:
    over, under = [], []
    for atom, power in t.factors:
        name = pretty_type(atom, subst, names) if isinstance(atom, Type) else atom
        text = name if abs(power) == 1 else f"{name}^{abs(power)}"
        (over if power > 0 else under).append(text)
    return f"num[{'/'.join(['*'.join(over) or '1', *under])}]"


def _r_tuple(t: TupleT, subst, names) -> str:
    return "(" + ", ".join(pretty_type(p, subst, names) for p in t.parts) + ")"


def _r_opt(t: OptT, subst, names) -> str:
    if isinstance(resolve(t.inner, subst or {}), Var):
        return "missing"  # an optional nothing has been assigned to yet
    return f"{_atom(t.inner, subst, names)}?"


def _r_fn(t: FnT, subst, names) -> str:
    rendered = []
    for i, p in enumerate(t.params):
        text = pretty_type(p, subst, names)
        if i < len(t.names):
            text = f"{t.names[i]}: {text}"
            if i >= t.required:
                text += " = ..."
        rendered.append(text)
    prefix = tyvar_source(t.tyvars, t.bounds)
    return f"fn{prefix}({', '.join(rendered)}) -> {pretty_type(t.ret, subst, names)}"


def _r_record(t: RecordT, subst, names) -> str:
    defaults = dict(t.defaults)
    parts = []
    for n, f in t.fields:
        part = f"{n}: {pretty_type(f, subst, names)}"
        if n in defaults:
            part += f" = {pretty(defaults[n])}"
        parts.append(part)
    return "{" + ", ".join(parts) + "}"


def _r_lit(t: LitT, subst, names) -> str:
    return pretty(t.value)


def _r_union(t: UnionT, subst, names) -> str:
    members = [pretty_type(m, subst, names) for m in t.members]
    # Past three, the ors stop reading as a choice and start reading as a
    # wall, so the same type says the same thing as a membership.
    if len(members) > 3:
        return f"{t.base.name} in [{', '.join(members)}]"
    return " or ".join(members)


def _r_refined(t: RefinedT, subst, names) -> str:
    return f"{pretty_type(t.base, subst, names)} where {t.label}"


def _r_app(t: AppT, subst, names) -> str:
    return f"{t.name}[{', '.join(pretty_type(a, subst, names) for a in t.args)}]"


def _r_scheme(t: AliasScheme, subst, names) -> str:
    return f"[{', '.join(t.tyvars)}] {pretty_type(t.body, subst, names)}"


def _r_and(t: AndT, subst, names) -> str:
    return f"{pretty_type(t.left, subst, names)} & {pretty_type(t.right, subst, names)}"


def _r_var(t: Var, subst, names) -> str:
    return "?"


_RENDER = {
    Prim: _r_name, Opaque: _r_name, TVar: _r_name, NamedT: _r_name,
    ListT: _r_list, DistT: _r_dist, StreamT: _r_stream, OptT: _r_opt,
    MapT: _r_map, SetT: _r_set, TableT: _r_table, ColumnT: _r_column, TupleT: _r_tuple,
    FnT: _r_fn, RecordT: _r_record, LitT: _r_lit, UnionT: _r_union,
    RefinedT: _r_refined, AppT: _r_app, AliasScheme: _r_scheme, AndT: _r_and,
    Var: _r_var, QuantityT: _r_quantity,
}
