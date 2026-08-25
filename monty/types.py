"""Type values for the checker. Structural records, media subtyping,
unification only for generic builtin instantiation and empty lists.
Schema types (literal unions, where constraints, defaults, Json) let a
type double as the validator that as, as? and validate run."""

from dataclasses import dataclass, field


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


Media = Opaque  # the media types were the first opaque types


IMAGE = Opaque("Image")
REGION = Opaque("Region")
AUDIO = Opaque("Audio")
TRANSCRIPT = Opaque("Transcript")
VIDEO = Opaque("Video")
CLIP = Opaque("Clip")
PTR = Opaque("ptr")
CELL = Opaque("cell")
SOCKET = Opaque("socket")

SUPERTYPE = {REGION: IMAGE, CLIP: VIDEO}


@dataclass(frozen=True)
class ListT(Type):
    elem: Type


@dataclass(frozen=True)
class StreamT(Type):
    """A lazy, single-use sequence. for pulls one element at a time."""

    elem: Type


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


def record(fields: dict, defaults: dict | None = None) -> RecordT:
    return RecordT(tuple(sorted(fields.items())), tuple(sorted((defaults or {}).items())))


@dataclass(frozen=True)
class LitT(Type):
    """A single literal value as a type, "USD" or 3 or true."""

    value: object
    kind: str  # num str bool


def lit(value) -> LitT:
    if isinstance(value, bool):
        return LitT(value, "bool")
    if isinstance(value, float):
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
        from .format import Formatter

        return Formatter("").expression(self.pred)


@dataclass(frozen=True)
class TVar(Type):
    """A declared type parameter, opaque inside its function's body."""

    name: str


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


def type_refs(t: Type):
    """Yield the declared-type names a type expression mentions."""
    if isinstance(t, NamedT):
        yield t.name
    elif isinstance(t, AppT):
        yield t.name
        for a in t.args:
            yield from type_refs(a)
    elif isinstance(t, (ListT, StreamT, DistT, OptT)):
        inner = (
            t.elem if isinstance(t, (ListT, StreamT))
            else t.payload if isinstance(t, DistT)
            else t.inner
        )
        yield from type_refs(inner)
    elif isinstance(t, FnT):
        for p in t.params:
            yield from type_refs(p)
        yield from type_refs(t.ret)
    elif isinstance(t, RecordT):
        for _, f in t.fields:
            yield from type_refs(f)
    elif isinstance(t, RefinedT):
        yield from type_refs(t.base)
    elif isinstance(t, AndT):
        yield from type_refs(t.left)
        yield from type_refs(t.right)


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
    from . import ast as A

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
    if isinstance(t, ListT):
        return ListT(substitute(t.elem, mapping))
    if isinstance(t, StreamT):
        return StreamT(substitute(t.elem, mapping))
    if isinstance(t, DistT):
        return DistT(substitute(t.payload, mapping))
    if isinstance(t, OptT):
        return OptT(substitute(t.inner, mapping))
    if isinstance(t, FnT):
        inner = {k: v for k, v in mapping.items() if k not in t.tyvars}
        return FnT(
            tuple(substitute(p, inner) for p in t.params), substitute(t.ret, inner),
            t.tyvars, t.names, t.min_args,
        )
    if isinstance(t, RecordT):
        return RecordT(tuple((n, substitute(f, mapping)) for n, f in t.fields), t.defaults)
    if isinstance(t, RefinedT):
        return RefinedT(substitute(t.base, mapping), t.pred)
    return t


def instantiate(t: Type) -> Type:
    """A fresh copy of a generic function type, its type parameters
    replaced by unification variables. Rank-1: happens at every mention."""
    if not isinstance(t, FnT) or not t.tyvars:
        return t
    mapping = {name: Var() for name in t.tyvars}
    return FnT(
        tuple(substitute(p, mapping) for p in t.params),
        substitute(t.ret, mapping),
        (), t.names, t.min_args,
    )


def contains_tvar(t: Type) -> bool:
    if isinstance(t, TVar):
        return True
    if isinstance(t, (ListT, StreamT)):
        return contains_tvar(t.elem)
    if isinstance(t, DistT):
        return contains_tvar(t.payload)
    if isinstance(t, OptT):
        return contains_tvar(t.inner)
    if isinstance(t, FnT):
        return any(contains_tvar(p) for p in t.params) or contains_tvar(t.ret)
    if isinstance(t, RecordT):
        return any(contains_tvar(f) for _, f in t.fields)
    if isinstance(t, RefinedT):
        return contains_tvar(t.base)
    return False


def resolve_named(t: Type, names: dict, tyvars: dict | None = None) -> Type:
    """Substitute declared type names and merge & compositions. Raises
    ValueError on an unknown name or an impossible &."""
    if isinstance(t, NamedT):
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
    if isinstance(t, AppT):
        target = names.get(t.name)
        if target is None:
            raise ValueError(f"unknown type {t.name!r}")
        if not isinstance(target, AliasScheme):
            raise ValueError(  # noqa: TRY004
                f"{t.name} is not generic and takes no type arguments"
            )
        if len(t.args) != len(target.tyvars):
            raise ValueError(
                f"{t.name} wants {len(target.tyvars)} type arguments, got {len(t.args)}"
            )
        args = tuple(resolve_named(a, names, tyvars) for a in t.args)
        return substitute(target.body, dict(zip(target.tyvars, args)))
    if isinstance(t, AndT):
        return merge_records(
            resolve_named(t.left, names, tyvars), resolve_named(t.right, names, tyvars)
        )
    if isinstance(t, ListT):
        return ListT(resolve_named(t.elem, names, tyvars))
    if isinstance(t, StreamT):
        return StreamT(resolve_named(t.elem, names, tyvars))
    if isinstance(t, DistT):
        return DistT(resolve_named(t.payload, names, tyvars))
    if isinstance(t, OptT):
        return OptT(resolve_named(t.inner, names, tyvars))
    if isinstance(t, FnT):
        return FnT(
            tuple(resolve_named(p, names, tyvars) for p in t.params),
            resolve_named(t.ret, names, tyvars),
            t.tyvars, t.names, t.min_args,
        )
    if isinstance(t, RecordT):
        return RecordT(tuple((n, resolve_named(f, names, tyvars)) for n, f in t.fields), t.defaults)
    if isinstance(t, RefinedT):
        return RefinedT(resolve_named(t.base, names, tyvars), t.pred)
    return t


_var_counter = [0]


@dataclass(eq=False)
class Var(Type):
    id: int = field(default_factory=lambda: _var_counter.__setitem__(0, _var_counter[0] + 1) or _var_counter[0])


def resolve(t: Type, subst: dict) -> Type:
    while isinstance(t, Var) and t.id in subst:
        t = subst[t.id]
    if isinstance(t, ListT):
        return ListT(resolve(t.elem, subst))
    if isinstance(t, StreamT):
        return StreamT(resolve(t.elem, subst))
    if isinstance(t, DistT):
        return DistT(resolve(t.payload, subst))
    if isinstance(t, OptT):
        return OptT(resolve(t.inner, subst))
    if isinstance(t, FnT):
        return FnT(
            tuple(resolve(p, subst) for p in t.params), resolve(t.ret, subst),
            t.tyvars, t.names, t.min_args,
        )
    if isinstance(t, RecordT):
        return RecordT(tuple((n, resolve(f, subst)) for n, f in t.fields), t.defaults)
    if isinstance(t, RefinedT):
        return t
    return t


def assignable(src: Type, dst: Type, subst: dict) -> bool:
    """Can a src value flow into a dst slot? Unifies vars as it goes."""
    src, dst = resolve(src, subst), resolve(dst, subst)
    if isinstance(dst, Var):
        subst[dst.id] = src
        return True
    if isinstance(src, Var):
        subst[src.id] = dst
        return True
    if src == dst:
        return True
    if isinstance(src, OptT) and isinstance(dst, OptT):
        return assignable(src.inner, dst.inner, subst)
    if isinstance(dst, OptT):
        return src == MISSING or assignable(src, dst.inner, subst)
    if isinstance(src, RefinedT):
        return assignable(src.base, dst, subst)
    if isinstance(dst, RefinedT):
        # Constraints check at as and at literal arguments; between typed
        # values a base flows in unchecked, the Ada subtype rule.
        return assignable(src, dst.base, subst)
    if isinstance(src, LitT):
        if isinstance(dst, LitT):
            return src == dst
        if isinstance(dst, UnionT):
            return src in dst.members
        return assignable(LIT_BASE[src.kind], dst, subst)
    if isinstance(src, UnionT):
        if isinstance(dst, UnionT):
            return all(m in dst.members for m in src.members)
        return assignable(src.base, dst, subst)
    if isinstance(src, Opaque) and isinstance(dst, Opaque):
        return SUPERTYPE.get(src) == dst
    if isinstance(src, ListT) and isinstance(dst, ListT):
        return assignable(src.elem, dst.elem, subst)
    if isinstance(src, StreamT) and isinstance(dst, StreamT):
        return assignable(src.elem, dst.elem, subst)
    if isinstance(src, DistT) and isinstance(dst, DistT):
        return assignable(src.payload, dst.payload, subst)
    if isinstance(src, RecordT) and isinstance(dst, RecordT):
        if [n for n, _ in src.fields] != [n for n, _ in dst.fields]:
            return False
        return all(
            assignable(sf, df, subst)
            for (_, sf), (_, df) in zip(src.fields, dst.fields)
        )
    if isinstance(src, FnT) and isinstance(dst, FnT):
        if len(src.params) != len(dst.params):
            return False
        return all(assignable(dp, sp, subst) for sp, dp in zip(src.params, dst.params)) and assignable(
            src.ret, dst.ret, subst
        )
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
    if isinstance(t, (Prim, Opaque)):
        return t.name
    if isinstance(t, ListT):
        elem = pretty_type(t.elem, subst, names)
        if isinstance(t.elem, (FnT, UnionT, RefinedT)):
            elem = f"({elem})"
        return f"{elem}[]"
    if isinstance(t, DistT):
        return f"Dist[{pretty_type(t.payload, subst, names)}]"
    if isinstance(t, StreamT):
        return f"Stream[{pretty_type(t.elem, subst, names)}]"
    if isinstance(t, OptT):
        if isinstance(resolve(t.inner, subst or {}), Var):
            return "missing"  # an optional nothing has been assigned to yet
        inner = pretty_type(t.inner, subst, names)
        if isinstance(t.inner, (FnT, UnionT, RefinedT)):
            inner = f"({inner})"
        return f"{inner}?"
    if isinstance(t, FnT):
        rendered = []
        for i, p in enumerate(t.params):
            text = pretty_type(p, subst, names)
            if i < len(t.names):
                text = f"{t.names[i]}: {text}"
                if i >= t.required:
                    text += " = ..."
            rendered.append(text)
        prefix = f"[{', '.join(t.tyvars)}]" if t.tyvars else ""
        return f"fn{prefix}({', '.join(rendered)}) -> {pretty_type(t.ret, subst, names)}"
    if isinstance(t, RecordT):
        defaults = dict(t.defaults)
        parts = []
        for n, f in t.fields:
            part = f"{n}: {pretty_type(f, subst, names)}"
            if n in defaults:
                part += f" = {pretty_value(defaults[n])}"
            parts.append(part)
        return "{" + ", ".join(parts) + "}"
    if isinstance(t, LitT):
        return pretty_value(t.value)
    if isinstance(t, UnionT):
        if len(t.members) > 3:
            values = ", ".join(pretty_type(m, subst, names) for m in t.members)
            return f"{t.base.name} in [{values}]"
        return " or ".join(pretty_type(m, subst, names) for m in t.members)
    if isinstance(t, RefinedT):
        return f"{pretty_type(t.base, subst, names)} where {t.label}"
    if isinstance(t, TVar):
        return t.name
    if isinstance(t, NamedT):
        return t.name
    if isinstance(t, AppT):
        return f"{t.name}[{', '.join(pretty_type(a, subst, names) for a in t.args)}]"
    if isinstance(t, AliasScheme):
        return f"[{', '.join(t.tyvars)}] {pretty_type(t.body, subst, names)}"
    if isinstance(t, AndT):
        return f"{pretty_type(t.left, subst, names)} & {pretty_type(t.right, subst, names)}"
    if isinstance(t, Var):
        return "?"
    return str(t)


def pretty_value(v) -> str:
    from .values import pretty

    return pretty(v)
