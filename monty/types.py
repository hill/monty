"""Type values for the checker. Structural records, media subtyping,
unification only for generic builtin instantiation and empty lists."""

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


@dataclass(frozen=True)
class Media(Type):
    name: str  # Image Region Audio Transcript Video Clip


IMAGE = Media("Image")
REGION = Media("Region")
AUDIO = Media("Audio")
TRANSCRIPT = Media("Transcript")
VIDEO = Media("Video")
CLIP = Media("Clip")

SUPERTYPE = {REGION: IMAGE, CLIP: VIDEO}


@dataclass(frozen=True)
class ListT(Type):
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


@dataclass(frozen=True)
class RecordT(Type):
    fields: tuple  # ((name, Type), ...) sorted by name


def record(fields: dict) -> RecordT:
    return RecordT(tuple(sorted(fields.items())))


_var_counter = [0]


@dataclass(eq=False)
class Var(Type):
    id: int = field(default_factory=lambda: _var_counter.__setitem__(0, _var_counter[0] + 1) or _var_counter[0])


def resolve(t: Type, subst: dict) -> Type:
    while isinstance(t, Var) and id(t) in subst:
        t = subst[id(t)]
    if isinstance(t, ListT):
        return ListT(resolve(t.elem, subst))
    if isinstance(t, DistT):
        return DistT(resolve(t.payload, subst))
    if isinstance(t, OptT):
        return OptT(resolve(t.inner, subst))
    if isinstance(t, FnT):
        return FnT(tuple(resolve(p, subst) for p in t.params), resolve(t.ret, subst))
    if isinstance(t, RecordT):
        return RecordT(tuple((n, resolve(f, subst)) for n, f in t.fields))
    return t


def assignable(src: Type, dst: Type, subst: dict) -> bool:
    """Can a src value flow into a dst slot? Unifies vars as it goes."""
    src, dst = resolve(src, subst), resolve(dst, subst)
    if isinstance(dst, Var):
        subst[id(dst)] = src
        return True
    if isinstance(src, Var):
        subst[id(src)] = dst
        return True
    if src == dst:
        return True
    if isinstance(dst, OptT):
        return src == MISSING or assignable(src, dst.inner, subst)
    if isinstance(src, Media) and isinstance(dst, Media):
        return SUPERTYPE.get(src) == dst
    if isinstance(src, ListT) and isinstance(dst, ListT):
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


def pretty_type(t: Type, subst: dict | None = None) -> str:
    if subst is not None:
        t = resolve(t, subst)
    if isinstance(t, (Prim, Media)):
        return t.name
    if isinstance(t, ListT):
        return f"list[{pretty_type(t.elem, subst)}]"
    if isinstance(t, DistT):
        return f"Dist[{pretty_type(t.payload, subst)}]"
    if isinstance(t, OptT):
        return f"{pretty_type(t.inner, subst)}?"
    if isinstance(t, FnT):
        params = ", ".join(pretty_type(p, subst) for p in t.params)
        return f"fn({params}) -> {pretty_type(t.ret, subst)}"
    if isinstance(t, RecordT):
        inner = ", ".join(f"{n}: {pretty_type(f, subst)}" for n, f in t.fields)
        return "{" + inner + "}"
    if isinstance(t, Var):
        return "?"
    return str(t)
