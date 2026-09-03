"""Coverage checking for match, Maranget's usefulness algorithm.

A pattern matrix covers a type when no value slips past every row. The
same question, asked of one arm against the arms above it, finds arms
that can never fire. Guarded arms are excluded from the matrix, because
a guard may fail, but each still gets its own reachability query.
"""

import json

from . import ast as A
from . import types as T
from .values import Duration

WILD = ("wild",)


def _strip(t):
    t = T.resolve(t, {}) if isinstance(t, T.Var) else t
    while isinstance(t, T.RefinedT):
        t = t.base
    return t


def _norm(pattern):
    match pattern:
        case A.PWild() | A.PBind():
            return WILD
        case A.PMissing():
            return ("missing",)
        case A.PLit(value=value, kind=kind):
            return ("lit", kind, value)
        case A.POr(options=options):
            return ("or", [_norm(option) for option in options])
        case A.PRecord(fields=fields):
            return ("record", {name: _norm(sub) for name, sub in fields})
        case A.PList(items=items, rest=rest):
            return ("list", [_norm(item) for item in items], rest is not None)
        case A.PTuple(items=items):
            return ("tuple", [_norm(item) for item in items])
    return WILD


def _expand(row):
    """Rows whose head is an or-pattern split into one row per option."""
    head = row[0]
    if head[0] == "or":
        for option in head[1]:
            yield from _expand([option, *row[1:]])
    else:
        yield row


def _signature(t, rows):
    """The constructor set for a column, or None when it is infinite."""
    t = _strip(t)
    if isinstance(t, T.OptT) or t == T.MISSING:
        return [("missing",), ("present",)]
    if t == T.BOOL:
        return [("lit", True), ("lit", False)]
    if isinstance(t, T.LitT):
        return [("lit", t.value)]
    if isinstance(t, T.UnionT):
        return [("lit", member.value) for member in t.members]
    if isinstance(t, T.RecordT):
        return [("record",)]
    if isinstance(t, T.TupleT):
        return [("tuple",)]
    if isinstance(t, T.ListT):
        longest = 0
        for row in rows:
            for expanded in _expand(row):
                if expanded[0][0] == "list":
                    longest = max(longest, len(expanded[0][1]))
        return [("len", n) for n in range(longest + 1)] + [("more", longest + 1)]
    return None


def _arity(ctor, t):
    t = _strip(t)
    if ctor[0] == "present":
        return [t.inner if isinstance(t, T.OptT) else T.Var()]
    if ctor[0] == "record":
        return [ft for _, ft in t.fields]
    if ctor[0] == "tuple":
        return list(t.parts)
    if ctor[0] in ("len", "more"):
        elem = t.elem if isinstance(t, T.ListT) else T.Var()
        return [elem] * ctor[1]
    return []


def _specialise(pattern, ctor, t):
    """The sub-row a pattern contributes under a constructor, or None."""
    t = _strip(t)
    width = len(_arity(ctor, t))
    if pattern is WILD:
        return [WILD] * width
    if ctor[0] == "missing":
        return [] if pattern[0] == "missing" else None
    if ctor[0] == "present":
        return None if pattern[0] == "missing" else [pattern]
    if ctor[0] == "lit":
        if pattern[0] == "lit" and pattern[2] == ctor[1] and (
            isinstance(pattern[2], bool) == isinstance(ctor[1], bool)
        ):
            return []
        return None
    if ctor[0] == "record":
        named = pattern[1]
        return [named.get(fname, WILD) for fname, _ in t.fields]
    if ctor[0] == "tuple":
        return list(pattern[1])
    if ctor[0] in ("len", "more"):
        items, has_rest = pattern[1], pattern[2]
        if not has_rest and (ctor[0] == "more" or len(items) != ctor[1]):
            return None
        if has_rest and len(items) > ctor[1]:
            return None
        return items + [WILD] * (width - len(items))
    return None


def _lit_source(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, str):
        return json.dumps(value, ensure_ascii=False)
    if isinstance(value, Duration):
        return value.monty_repr()
    if isinstance(value, float) and value.is_integer():
        return str(int(value))
    return str(value)


def _render(ctor, t, subs):
    t = _strip(t)
    if ctor[0] == "missing":
        return "missing"
    if ctor[0] == "present":
        return subs[0] if subs[0] != "_" else "a present value"
    if ctor[0] == "lit":
        return _lit_source(ctor[1])
    if ctor[0] == "record":
        shown = [
            f"{fname}: {sub}"
            for (fname, _), sub in zip(t.fields, subs)
            if sub != "_"
        ]
        return f"{{{', '.join(shown)}}}" if shown else "_"
    if ctor[0] == "tuple":
        return f"({', '.join(subs)})"
    if ctor[0] == "len":
        return f"[{', '.join(subs)}]"
    if ctor[0] == "more":
        return f"[{', '.join(subs)}, ...]"
    return "_"


def _fresh_literal(t, rows):
    """A literal no row mentions, as the witness for an infinite column."""
    t = _strip(t)
    seen = set()
    for row in rows:
        for expanded in _expand(row):
            if expanded[0][0] == "lit":
                seen.add(expanded[0][2])
    if not seen:
        return "_"
    if t == T.NUM:
        value = 0.0
        while value in seen:
            value += 1
        return _lit_source(value)
    if t == T.STR:
        for candidate in ("x", "y", "z"):
            if candidate not in seen:
                return _lit_source(candidate)
    return "_"


def _useful(rows, query, types):
    """A witness row matching the query but no row, or None."""
    if not types:
        return None if rows else []
    t, q = types[0], query[0]
    if q[0] == "or":
        for option in q[1]:
            witness = _useful(rows, [option, *query[1:]], types)
            if witness is not None:
                return witness
        return None
    if q is not WILD:
        ctor = _ctor_of(q, t)
        return _try_ctor(rows, query, types, ctor, sub_query=None)
    signature = _signature(t, rows)
    if signature is not None:
        for ctor in signature:
            witness = _try_ctor(rows, query, types, ctor, sub_query=WILD)
            if witness is not None:
                return witness
        return None
    remaining = []
    for row in rows:
        for expanded in _expand(row):
            if expanded[0] is WILD:
                remaining.append(expanded[1:])
    witness = _useful(remaining, query[1:], types[1:])
    if witness is None:
        return None
    return [_fresh_literal(t, rows), *witness]


def _ctor_of(pattern, t):
    t = _strip(t)
    if pattern[0] == "missing":
        return ("missing",)
    if isinstance(t, T.OptT) or t == T.MISSING:
        return ("present",)
    if pattern[0] == "lit":
        return ("lit", pattern[2])
    if pattern[0] == "record":
        return ("record",)
    if pattern[0] == "tuple":
        return ("tuple",)
    if pattern[0] == "list":
        items, has_rest = pattern[1], pattern[2]
        return ("more", len(items)) if has_rest else ("len", len(items))
    return ("record",)


def _try_ctor(rows, query, types, ctor, sub_query):
    t = types[0]
    sub_types = _arity(ctor, t)
    specialised = []
    for row in rows:
        for expanded in _expand(row):
            sub = _specialise(expanded[0], ctor, t)
            if sub is not None:
                specialised.append(sub + expanded[1:])
    if sub_query is WILD:
        new_query = [WILD] * len(sub_types) + query[1:]
    else:
        sub = _specialise(query[0], ctor, t)
        if sub is None:
            return None
        new_query = sub + query[1:]
    witness = _useful(specialised, new_query, sub_types + types[1:])
    if witness is None:
        return None
    width = len(sub_types)
    return [_render(ctor, t, witness[:width]), *witness[width:]]


def check_match(subject_type, arms, subst) -> tuple[str | None, list[int]]:
    """Returns (a witness the arms miss or None, unreachable arm indexes)."""
    subject_type = T.resolve(subject_type, subst)
    unreachable = []
    covering = []
    for index, arm in enumerate(arms):
        query = _norm(arm.pattern)
        if _useful(covering, [query], [subject_type]) is None:
            unreachable.append(index)
        if arm.guard is None:
            covering.append([query])
    witness_row = _useful(covering, [WILD], [subject_type])
    witness = witness_row[0] if witness_row is not None else None
    return witness, unreachable
