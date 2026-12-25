"""Coverage checking for match, Maranget's usefulness algorithm.

A pattern matrix covers a type when no value slips past every row. The
same question, asked of one arm against the arms above it, finds arms
that can never fire. Guarded arms are excluded from the matrix, because
a guard may fail, but each still gets its own reachability query.
"""

from dataclasses import dataclass

from . import ast as A
from . import types as T
from .values import Duration

# A pattern with its bindings, guards and positions dropped, which is all
# the algorithm reads. The names mirror the AST's, since _norm is a
# straight translation of one into the other.


@dataclass(frozen=True)
class Wild:
    """_, or a name, or a field nobody mentioned. Everything reaches it."""


@dataclass(frozen=True)
class PMissing:
    pass


@dataclass(frozen=True)
class PLit:
    kind: str
    value: object


@dataclass(frozen=True)
class POr:
    options: tuple


@dataclass(frozen=True)
class PRecord:
    fields: dict  # field name to pattern


@dataclass(frozen=True)
class PList:
    items: tuple
    rest: bool


@dataclass(frozen=True)
class PTuple:
    items: tuple


WILD = Wild()


# One way a value of the subject's type can be built. A column is covered
# when every constructor in its signature is, so these are what the rows
# are split by.


@dataclass(frozen=True)
class Missing:
    pass


@dataclass(frozen=True)
class Present:
    """Any value an optional holds, as against the absence of one."""


@dataclass(frozen=True)
class Lit:
    value: object


@dataclass(frozen=True)
class Record:
    pass


@dataclass(frozen=True)
class Tuple:
    pass


@dataclass(frozen=True)
class Len:
    count: int


@dataclass(frozen=True)
class More:
    """A list longer than every length the arms spell out."""
    count: int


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
            return PMissing()
        case A.PLit(value=value, kind=kind):
            return PLit(kind, value)
        case A.POr(options=options):
            return POr(tuple(_norm(option) for option in options))
        case A.PRecord(fields=fields):
            return PRecord({name: _norm(sub) for name, sub in fields})
        case A.PList(items=items, rest=rest):
            return PList(tuple(_norm(item) for item in items), rest is not None)
        case A.PTuple(items=items):
            return PTuple(tuple(_norm(item) for item in items))
    return WILD


def _expand(row):
    """Rows whose head is an or-pattern split into one row per option."""
    head = row[0]
    if isinstance(head, POr):
        for option in head.options:
            yield from _expand([option, *row[1:]])
    else:
        yield row


def _signature(t, rows):
    """The constructor set for a column, or None when it is infinite."""
    t = _strip(t)
    if isinstance(t, T.OptT) or t == T.MISSING:
        return [Missing(), Present()]
    if t == T.BOOL:
        return [Lit(True), Lit(False)]
    if isinstance(t, T.LitT):
        return [Lit(t.value)]
    if isinstance(t, T.UnionT):
        return [Lit(member.value) for member in t.members]
    if isinstance(t, T.RecordT):
        return [Record()]
    if isinstance(t, T.TupleT):
        return [Tuple()]
    if isinstance(t, T.ListT):
        longest = 0
        for row in rows:
            for expanded in _expand(row):
                if isinstance(expanded[0], PList):
                    longest = max(longest, len(expanded[0].items))
        return [Len(n) for n in range(longest + 1)] + [More(longest + 1)]
    return None


def _arity(ctor, t):
    t = _strip(t)
    if isinstance(ctor, Present):
        return [t.inner if isinstance(t, T.OptT) else T.Var()]
    if isinstance(ctor, Record):
        return [ft for _, ft in t.fields]
    if isinstance(ctor, Tuple):
        return list(t.parts)
    if isinstance(ctor, (Len, More)):
        elem = t.elem if isinstance(t, T.ListT) else T.Var()
        return [elem] * ctor.count
    return []


def _specialise(pattern, ctor, t):
    """The sub-row a pattern contributes under a constructor, or None."""
    t = _strip(t)
    width = len(_arity(ctor, t))
    if isinstance(pattern, Wild):
        return [WILD] * width
    if isinstance(ctor, Missing):
        return [] if isinstance(pattern, PMissing) else None
    if isinstance(ctor, Present):
        return None if isinstance(pattern, PMissing) else [pattern]
    if isinstance(ctor, Lit):
        # true and 1 are the same number to Python and different values
        # here, so the kinds have to agree as well as the values.
        if isinstance(pattern, PLit) and pattern.value == ctor.value and (
            isinstance(pattern.value, bool) == isinstance(ctor.value, bool)
        ):
            return []
        return None
    if isinstance(ctor, Record):
        return [pattern.fields.get(fname, WILD) for fname, _ in t.fields]
    if isinstance(ctor, Tuple):
        return list(pattern.items)
    if isinstance(ctor, (Len, More)):
        items = list(pattern.items)
        if not pattern.rest and (isinstance(ctor, More) or len(items) != ctor.count):
            return None
        if pattern.rest and len(items) > ctor.count:
            return None
        return items + [WILD] * (width - len(items))
    return None


def _lit_pattern(value) -> A.PLit:
    """A value as the pattern that matches it. A duration arrives as the
    object and a PLit holds its seconds, as the parser writes one."""
    if isinstance(value, bool):
        return A.PLit(value, "bool")
    if isinstance(value, str):
        return A.PLit(value, "str")
    if isinstance(value, Duration):
        return A.PLit(value.seconds, "dur")
    return A.PLit(value, "num")


def _render(ctor, t, subs):
    """The witness for one constructor, as a pattern. Its arguments are
    already witnesses, so this only wraps them in the shape."""
    t = _strip(t)
    if isinstance(ctor, Missing):
        return A.PMissing()
    if isinstance(ctor, Present):
        # A bare _ here would read as "any value, missing included", which
        # is the case the arms did cover.
        if isinstance(subs[0], A.PWild):
            return A.PBind("a present value")
        return subs[0]
    if isinstance(ctor, Lit):
        return _lit_pattern(ctor.value)
    if isinstance(ctor, Record):
        # A field the arms already cover says nothing about why they miss.
        shown = [
            (fname, sub)
            for (fname, _), sub in zip(t.fields, subs)
            if not isinstance(sub, A.PWild)
        ]
        return A.PRecord(shown) if shown else A.PWild()
    if isinstance(ctor, Tuple):
        return A.PTuple(list(subs))
    if isinstance(ctor, Len):
        return A.PList(list(subs))
    if isinstance(ctor, More):
        return A.PList(list(subs), A.PBind(""))
    return A.PWild()


def _source(pattern) -> str:
    # The formatter is the only spelling of a pattern, and it reaches this
    # module through the checker, so this import cannot sit at the top.
    from .format import Formatter

    return Formatter("").pattern_source(pattern)


def _lit_source(value) -> str:
    """One literal as it would be written."""
    return _source(_lit_pattern(value))


def _fresh_literal(t, rows):
    """A literal no row mentions, as the witness for an infinite column."""
    t = _strip(t)
    seen = set()
    for row in rows:
        for expanded in _expand(row):
            if isinstance(expanded[0], PLit):
                seen.add(expanded[0].value)
    if not seen:
        return A.PWild()
    if T.numeric(t):
        value = 0.0
        while value in seen:
            value += 1
        return _lit_pattern(value)
    if t == T.STR:
        for candidate in ("x", "y", "z"):
            if candidate not in seen:
                return _lit_pattern(candidate)
    return A.PWild()


def _useful(rows, query, types):
    """A witness row matching the query but no row, or None."""
    if not types:
        return None if rows else []
    t, q = types[0], query[0]
    if isinstance(q, POr):
        for option in q.options:
            witness = _useful(rows, [option, *query[1:]], types)
            if witness is not None:
                return witness
        return None
    if not isinstance(q, Wild):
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
            if isinstance(expanded[0], Wild):
                remaining.append(expanded[1:])
    witness = _useful(remaining, query[1:], types[1:])
    if witness is None:
        return None
    return [_fresh_literal(t, rows), *witness]


def _ctor_of(pattern, t):
    t = _strip(t)
    if isinstance(pattern, PMissing):
        return Missing()
    if isinstance(t, T.OptT) or t == T.MISSING:
        return Present()
    if isinstance(pattern, PLit):
        return Lit(pattern.value)
    if isinstance(pattern, PTuple):
        return Tuple()
    if isinstance(pattern, PList):
        count = len(pattern.items)
        return More(count) if pattern.rest else Len(count)
    return Record()


def _try_ctor(rows, query, types, ctor, sub_query):
    t = types[0]
    sub_types = _arity(ctor, t)
    specialised = []
    for row in rows:
        for expanded in _expand(row):
            sub = _specialise(expanded[0], ctor, t)
            if sub is not None:
                specialised.append(sub + expanded[1:])
    if isinstance(sub_query, Wild):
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
    witness = _source(witness_row[0]) if witness_row is not None else None
    return witness, unreachable
