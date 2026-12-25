"""Typing a method call from its line in signatures.py.

The table says what a method takes and returns in monty's own notation.
This binds that notation to the receiver's actual type, checks each
argument against it and instantiates the return. A few methods need more
than the notation can say, and each of those carries a side condition
beside the table rather than a handler of its own.
"""

from __future__ import annotations

from functools import cache

from . import ast as A
from . import types as T
from .signatures import (
    SIGNATURES,
    Sig,
    TApp,
    TFn,
    TList,
    TName,
    TOpt,
    TRecord,
    TVar,
    parse_type,
)
from .types import (
    BOOL,
    DUR,
    NUM,
    STR,
    FnT,
    ListT,
    MapT,
    OptT,
    SetT,
    StreamT,
    Var,
    orderable,
    resolve,
)

NAMES = {
    "num": NUM,
    "str": STR,
    "bool": BOOL,
    "dur": DUR,
    "nil": T.NIL,
    "Json": T.JSONT,
    "Image": T.IMAGE,
    "Region": T.REGION,
    "Audio": T.AUDIO,
    "Transcript": T.TRANSCRIPT,
    "Video": T.VIDEO,
    "Clip": T.CLIP,
    "Colour": T.COLOUR,
    "Socket": T.SOCKET,
}


ONE_ARGUMENT = {
    "Set": SetT,
    "Stream": StreamT,
    "Dist": T.DistT,
    "Table": T.TableT,
    "Column": T.ColumnT,
}


def receiver_key(ot: T.Type) -> str | None:
    """The table's name for what a value is, or None for a type with no
    methods at all."""
    if isinstance(ot, ListT):
        return "T[]"
    if ot == STR:
        return "str"
    if isinstance(ot, StreamT):
        return "Stream[T]"
    if isinstance(ot, MapT):
        return "Map[K, V]"
    if isinstance(ot, SetT):
        return "Set[T]"
    if isinstance(ot, T.TableT):
        return "Table[T]"
    if isinstance(ot, T.ColumnT):
        return "Column[T]"
    if isinstance(ot, T.Opaque):
        return ot.name
    if ot == T.JSONT:
        return "Json"
    return None


def lookup(ot: T.Type, name: str) -> Sig | None:
    key = receiver_key(ot)
    if key is None:
        return None
    sig = SIGNATURES.get((key, name))
    if sig is None and ot in T.SUPERTYPE:
        sig = SIGNATURES.get((T.SUPERTYPE[ot].name, name))
    return sig


@cache
def receiver_shape(recv: str):
    return parse_type(recv)


def bind_receiver(shape, t: T.Type, binding: dict) -> bool:
    """Match the declared receiver against the real one, filling in the
    type variables. An unresolved part of the receiver matches anything
    and leaves its variable open, so `[].compact()` still types."""
    if isinstance(shape, TVar):
        binding[shape.name] = t
        return True
    if isinstance(t, Var):
        return True
    if isinstance(shape, TList):
        return isinstance(t, ListT) and bind_receiver(shape.elem, t.elem, binding)
    if isinstance(shape, TOpt):
        return isinstance(t, OptT) and bind_receiver(shape.inner, t.inner, binding)
    if isinstance(shape, TApp):
        parts = _app_parts(t, shape.name)
        return parts is not None and all(
            bind_receiver(inner, part, binding) for inner, part in zip(shape.args, parts)
        )
    if shape.name == "num":
        return T.numeric(t)
    return T.SUPERTYPE.get(t, t) == NAMES[shape.name]


def _app_parts(t: T.Type, name: str):
    if name == "Map" and isinstance(t, MapT):
        return (t.key, t.value)
    if name == "Set" and isinstance(t, SetT):
        return (t.elem,)
    if name == "Stream" and isinstance(t, StreamT):
        return (t.elem,)
    if name == "Table" and isinstance(t, T.TableT):
        return (t.elem,)
    if name == "Column" and isinstance(t, T.ColumnT):
        return (t.elem,)
    if name == "Dist" and isinstance(t, T.DistT):
        return (t.payload,)
    return None


def to_type(shape, binding: dict) -> T.Type:
    """A declared type as a monty type. A variable the receiver did not
    bind is fresh, and the same fresh variable wherever it recurs, which
    is how `map`'s U reaches its return from its function."""
    if isinstance(shape, TVar):
        return binding.setdefault(shape.name, Var())
    if isinstance(shape, TName):
        return NAMES[shape.name]
    if isinstance(shape, TList):
        return ListT(to_type(shape.elem, binding))
    if isinstance(shape, TOpt):
        return OptT(to_type(shape.inner, binding))
    if isinstance(shape, TFn):
        return FnT(tuple(to_type(p, binding) for p in shape.params), to_type(shape.ret, binding))
    if isinstance(shape, TRecord):
        return T.record({name: to_type(f, binding) for name, f in shape.fields})
    args = [to_type(a, binding) for a in shape.args]
    if shape.name == "Map":
        return MapT(*args)
    return ONE_ARGUMENT[shape.name](*args)


def wants(sig: Sig) -> str:
    positional = [p.render() for p in sig.params if not p.named_only]
    keyword = [f"{p.name}:" for p in sig.params if p.named_only]
    if not positional and not keyword:
        return f"{sig.name} takes no arguments"
    text = f"{sig.name} wants ({', '.join(positional)})" if positional else f"{sig.name} takes"
    if keyword:
        text += " " + (" and ".join(keyword) if len(keyword) < 3 else ", ".join(keyword))
    return text


def check_method(c, node, ot: T.Type, name: str, args: list, named: list):
    """The type of `ot.name(args, named)`, or None when the table has no
    such method, which leaves the caller to say so."""
    sig = lookup(ot, name)
    if sig is None:
        return None
    override = OVERRIDES.get((sig.key, name))
    if override is not None:
        return override(c, node, ot, args, named)
    binding: dict = {}
    if not bind_receiver(receiver_shape(sig.recv), ot, binding):
        return c.error(node, f"{name} wants {sig.recv}, got {c.pretty(ot)}")
    positional = [p for p in sig.params if not p.named_only]
    hint = HINTS.get((sig.key, name))
    if len(args) > len(positional):
        return c.error(node, wants(sig), hint=hint)
    given = {p.name: arg for p, arg in zip(positional, args)}
    for label, value in named:
        param = next((p for p in sig.params if p.name == label), None)
        if param is None:
            c.expr(value)
            return c.error(node, f"{name} has no argument {label!r}", hint=hint or wants(sig))
        if label in given:
            c.expr(value)
            return c.error(node, f"{name}'s {label} is given twice")
        given[label] = value
    if any(not p.optional and p.name not in given for p in sig.params):
        return c.error(node, wants(sig), hint=hint)
    types: dict = {}
    for param in sig.params:
        if param.name not in given:
            continue
        want = to_type(param.type, binding)
        arg = given[param.name]
        only = len(positional) == 1 and param.name == positional[0].name
        what = name if only else f"{name}'s {param.name}"
        types[param.name] = resolve(c.expr(arg, want), c.subst)
        c.expect(arg, types[param.name], want, what)
    side = SIDE_CONDITIONS.get((sig.key, name))
    if side is not None:
        refused = side(c, node, ot, binding, given)
        if refused is not None:
            return refused
    return resolve(to_type(sig.ret, binding), c.subst)


# A worked call, for the methods whose shape a signature alone does not
# make obvious.
HINTS = {
    ("T[]", "sort"): "xs.sort(by: fn(o) => o.total, desc: true)",
    ("T[]", "unique"): "xs.unique(by: fn(o) => o.id)",
    ("T[]", "sum_by"): "xs.sum_by(fn(o) => o.total)",
    ("T[]", "min_by"): "xs.min_by(fn(o) => o.total)",
    ("T[]", "max_by"): "xs.max_by(fn(o) => o.total)",
    ("T[]", "chunk"): "xs.chunk(3) or xs.chunk(by: fn(o) => o.grade)",
    ("Socket", "lines"): "lines(idle: 5s)",
}


# Side conditions. Each says what the notation cannot, and returns the
# error type when the call is refused, or None to let it through.


def order_hint(t, fallback: str) -> str:
    """A type parameter with no bound is one word away from working, so
    point at the word rather than at the by: escape hatch."""
    if isinstance(t, T.TVar):
        return f"declare it [{t.name}: ord]"
    return fallback


def _sort(c, node, ot, binding, given):
    if "by" not in given:
        if not orderable(ot.elem):
            return c.error(
                node,
                f"cannot sort {c.pretty(ot)}, {c.pretty(ot.elem)} has no order",
                hint=order_hint(ot.elem, "xs.sort(by: fn(o) => o.total)"),
            )
        return None
    return _ordered_key(c, node, binding, "sort's by returns")


def _ordered_key(c, node, binding, what: str):
    found = resolve(binding["K"], c.subst)
    if not orderable(found):
        return c.error(node, f"{what} {c.pretty(found)}, which has no order")
    return None


def _table_sort(c, node, ot, binding, given):
    return _ordered_key(c, node, binding, "sort's by returns")


def _group_by(c, node, ot, binding, given):
    return _ordered_key(c, node, binding, "group_by's key returns")


def _same_unit(c, node, ot, binding, given):
    """A total, an average and a spread are in the unit of the values."""
    return ot.elem


def _extreme(c, node, ot, binding, given):
    if orderable(ot.elem):
        return None
    return c.error(
        node,
        f"cannot take the {node.name} of {c.pretty(ot)}",
        hint=order_hint(ot.elem, f"xs.{node.name}_by(fn(o) => o.total)"),
    )


def _extreme_by(c, node, ot, binding, given):
    return _ordered_key(c, node, binding, f"{node.name}'s key returns")


# The types a tally can key on: value equality, and a presentation a
# reader recognises. Records are the interesting exclusion, and grouping
# records by a key is a different feature.
TALLIABLE = (NUM, STR, BOOL, DUR, T.COLOUR)


def _tally(c, node, ot, binding, given):
    elem = ot.elem
    if isinstance(elem, Var) or elem in TALLIABLE:
        return None
    return c.error(
        node,
        f"tally wants values that compare by value, got {c.pretty(elem)}",
        hint="num, str, bool, dur and Colour do",
    )


def _chunk(c, node, ot, binding, given):
    if len(given) == 1:
        return None
    return c.error(
        node,
        "chunk wants a size or a by, and not both",
        hint="xs.chunk(3) or xs.chunk(by: fn(o) => o.grade)",
    )


def keyable(c, node, t, what: str) -> None:
    """monty hashes exactly the types it can order, so one rule serves
    both. An unresolved key is judged wherever it is pinned down."""
    got = resolve(t, c.subst)
    if not isinstance(got, Var) and not orderable(got):
        c.error(node, f"a {what} must have an order, and {c.pretty(got)} has none")


def _map_key(c, node, ot, binding, given):
    keyable(c, node, ot.key, "map key")


def _set_elem(c, node, ot, binding, given):
    keyable(c, node, ot.elem, "set element")


SIDE_CONDITIONS = {
    ("T[]", "sort"): _sort,
    ("T[]", "min"): _extreme,
    ("T[]", "max"): _extreme,
    ("T[]", "min_by"): _extreme_by,
    ("T[]", "max_by"): _extreme_by,
    ("T[]", "tally"): _tally,
    ("T[]", "chunk"): _chunk,
    ("Table[T]", "sort"): _table_sort,
    ("Table[T]", "group_by"): _group_by,
    ("Column[T]", "sum"): _same_unit,
    ("Column[T]", "mean"): _same_unit,
    ("Column[T]", "sd"): _same_unit,
    ("Column[T]", "min"): _extreme,
    ("Column[T]", "max"): _extreme,
    ("Map[K, V]", "get"): _map_key,
    ("Map[K, V]", "has"): _map_key,
    ("Map[K, V]", "remove"): _map_key,
    ("Set[T]", "add"): _set_elem,
    ("Set[T]", "has"): _set_elem,
    ("Set[T]", "remove"): _set_elem,
}


def _ask(c, node, ot, args, named):
    """`ask` answers a question with text, and a record type or a record
    of type names with that record, so its return depends on the
    argument's syntax rather than its type."""
    if named or len(args) != 1:
        return c.error(node, "ask wants one question or one schema record")
    arg = args[0]
    t = c.type_argument(arg) if isinstance(arg, A.Name) else None
    if t is not None:
        if ot not in (T.IMAGE, T.REGION):
            return c.error(node, "schema extraction works on images only")
        if not isinstance(t, T.RecordT):
            return c.error(arg, f"ask wants a record type, {arg.ident} is {c.pretty(t)}")
        return t
    if isinstance(arg, A.RecordLit):
        if ot not in (T.IMAGE, T.REGION):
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
    if isinstance(at, T.RecordT):
        return c.error(arg, "ask schemas must be record literals")
    c.expect(arg, at, STR, "ask")
    return STR


def _with(c, node, ot, args, named):
    """The new columns' names are the caller's own, so the row type that
    comes back is built from the call."""
    hint = "t.with(speed: t.distance / t.time)"
    if args:
        return c.error(node, "with takes each column by name", hint=hint)
    row = resolve(ot.elem, c.subst)
    if not isinstance(row, T.RecordT):
        return c.error(node, f"with needs a known row type, got {c.pretty(ot)}")
    fields = dict(row.fields)
    for name, value in named:
        vt = resolve(c.expr(value), c.subst)
        if isinstance(vt, (T.ColumnT, ListT)):
            fields[name] = vt.elem
        elif not isinstance(vt, Var):
            c.error(value, f"with's {name} wants a column or a list, got {c.pretty(vt)}", hint=hint)
    return T.TableT(T.record(fields))


OVERRIDES = {
    ("Table[T]", "with"): _with,
    ("Image", "ask"): _ask,
    ("Audio", "ask"): _ask,
    ("Video", "ask"): _ask,
}
