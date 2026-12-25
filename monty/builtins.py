"""Typing a call to a builtin. Each handler returns the result type and
records its own diagnostics against the checker it is given. They mirror
install_builtins in interp.py, and `c` is the Checker making the call."""

from . import types as T
from .lexer import KEYWORDS
from .methods import keyable
from .parser import TYPE_NAMES, WRAPPERS
from .signatures import SIGNATURES
from .types import (
    AUDIO,
    BOOL,
    COLOUR,
    DUR,
    IMAGE,
    JSONT,
    NIL,
    NUM,
    STR,
    VIDEO,
    VIEW,
    DistT,
    FnT,
    ListT,
    OptT,
    RecordT,
    StreamT,
    Var,
)

#: The builtins a where constraint may call, which is every pure one.
PURE_PRED_BUILTINS = {"len", "abs", "round", "floor", "min", "max", "num", "str", "range"}


def _simple(param_types, ret):
    def handler(c, node, args, arg_types):
        if len(arg_types) != len(param_types):
            return c.error(node, f"wanted {len(param_types)} arguments, got {len(arg_types)}")
        for a, at, pt in zip(args, arg_types, param_types):
            c.expect(a, at, pt, "argument")
        return ret

    handler.ret = ret
    return handler


def _numbers(t) -> bool:
    """A number, or a distribution or a column of them, in any unit."""
    if isinstance(t, (DistT, T.ColumnT)):
        t = t.elem if isinstance(t, T.ColumnT) else t.payload
    return T.numeric(t)


def _numeric_lift(c, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "wanted 1 argument")
    at = arg_types[0]
    if _numbers(at):
        return at
    return c.error(node, f"wanted num or Dist[num], got {c.pretty(at)}")


def _round_builtin(c, node, args, arg_types):
    if len(arg_types) not in (1, 2):
        return c.error(node, "round wants (value) or (value, places)")
    at = arg_types[0]
    if not _numbers(at):
        return c.error(node, f"round wants num or Dist[num], got {c.pretty(at)}")
    if len(args) == 2:
        c.expect(args[1], arg_types[1], NUM, "round's places")
    return at


def _choice(c, node, args, arg_types):
    if len(arg_types) != 1 or not isinstance(arg_types[0], ListT):
        return c.error(node, "choice wants a list")
    return DistT(arg_types[0].elem)


def _sample(c, node, args, arg_types):
    if len(arg_types) != 1 or not isinstance(arg_types[0], DistT):
        return c.error(node, "sample wants a distribution")
    return arg_types[0].payload


def _mean(name):
    def handler(c, node, args, arg_types):
        if len(arg_types) != 1 or not (isinstance(arg_types[0], DistT) and _numbers(arg_types[0])):
            got = c.pretty(arg_types[0]) if arg_types else "nothing"
            return c.error(node, f"{name} wants a numeric distribution, got {got}")
        return arg_types[0].payload

    return handler


def _prob(c, node, args, arg_types):
    if len(arg_types) == 1 and arg_types[0] in (DistT(BOOL), BOOL):
        return NUM
    return c.error(node, "p wants a boolean-valued distribution, like p(d > 3)")


def _observe(c, node, args, arg_types):
    if len(args) != 2:
        return c.error(node, "observe wants (distribution, value)", hint="observe(d, 0.3, sd: 0.1)")
    c.expect(args[0], arg_types[0], DistT(NUM), "observe's distribution")
    c.expect(args[1], arg_types[1], NUM, "observe's value")
    for name, value in node.named:
        if name != "sd":
            return c.error(node, f"observe has no argument {name!r}", hint="observe(d, 0.3, sd: 0.1)")
        c.expect(value, c.expr(value), NUM, "observe's sd")
    return DistT(BOOL)


def _ess(c, node, args, arg_types):
    if len(args) != 1 or not isinstance(arg_types[0], DistT):
        return c.error(node, "ess wants one distribution")
    return NUM


def _given(c, node, args, arg_types):
    if len(arg_types) != 2 or not isinstance(arg_types[0], DistT):
        return c.error(node, "given wants (distribution, condition)")
    c.expect(args[1], arg_types[1], DistT(BOOL), "given's condition")
    return arg_types[0]


def _distribution_view(name, *, numeric=False):
    def handler(c, node, args, arg_types):
        if len(arg_types) != 1 or not isinstance(arg_types[0], DistT):
            return c.error(node, f"{name} wants a distribution")
        if numeric and arg_types[0] != DistT(NUM):
            return c.error(node, f"{name} wants a numeric distribution")
        return VIEW

    return handler


def _slider(c, node, args, arg_types):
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


def _print(c, node, args, arg_types):
    return NIL


def _fail_builtin(c, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "fail wants one message")
    c.expect(args[0], arg_types[0], STR, "fail")
    # It never returns, so it fits wherever it is written.
    return Var()


def _json_of_builtin(c, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "json_of wants one value")
    return JSONT


def _fields(c, node, args, arg_types):
    # A type parameter may well be a record: `fn insert[R](row: R)` is how a
    # function accepts any shape, so trust it and let the runtime check.
    if len(arg_types) != 1 or not isinstance(
        arg_types[0], (RecordT, T.TableT, T.TVar, Var)
    ):
        return c.error(node, "fields wants a record")
    return ListT(STR)


def _len(c, node, args, arg_types):
    holders = (ListT, RecordT, T.MapT, T.SetT, T.TableT, T.ColumnT)
    if len(arg_types) == 1 and (isinstance(arg_types[0], holders) or arg_types[0] == STR):
        return NUM
    return c.error(node, "len wants a list, string, record, map, set, table or column")


def _range(c, node, args, arg_types):
    if len(arg_types) not in (1, 2, 3) or any(t != NUM for t in arg_types):
        return c.error(node, "range wants one to three numbers")
    return ListT(NUM)


def _rgb(c, node, args, arg_types):
    if len(arg_types) not in (3, 4) or any(t != NUM for t in arg_types):
        return c.error(node, "rgb wants three or four numbers, each 0 to 255")
    return COLOUR


def _minmax(name):
    def handler(c, node, args, arg_types):
        if len(arg_types) < 2:
            return c.error(node, f"{name} wants two or more numbers", hint=f"xs.{name}() for a list")
        # The first says which unit the rest have to be in.
        want = arg_types[0] if T.numeric(arg_types[0]) else NUM
        for a, at in zip(args, arg_types):
            c.expect(a, at, want, name)
        return want

    return handler


def _str_of(c, node, args, arg_types):
    if len(arg_types) != 1:
        return c.error(node, "str wants 1 argument")
    return STR


def _num_of(c, node, args, arg_types):
    if len(arg_types) == 1 and arg_types[0] in (NUM, STR):
        return NUM
    return c.error(node, "num wants a number or a string")


def _map_of(c, node, args, arg_types):
    if args:
        return c.error(node, "Map takes no arguments", hint="let counts = Map()")
    return T.MapT(Var(), Var())


def _set_of(c, node, args, arg_types):
    if not args:
        return T.SetT(Var())
    if len(arg_types) != 1 or not isinstance(arg_types[0], ListT):
        return c.error(node, "Set wants nothing, or one list to start from")
    keyable(c, node, arg_types[0].elem, "set element")
    return T.SetT(arg_types[0].elem)


TABLE_HINT = "Table([{x: 1, y: 2}]) from rows, or Table({x: [1], y: [2]}) from columns"


def _table_of(c, node, args, arg_types):
    if not args:
        return T.TableT(Var())
    got = arg_types[0]
    if len(args) == 1 and isinstance(got, ListT) and isinstance(got.elem, (RecordT, T.TVar, Var)):
        return T.TableT(got.elem)
    if len(args) == 1 and isinstance(got, RecordT):
        held = {name: ft for name, ft in got.fields if isinstance(ft, (ListT, T.ColumnT))}
        if len(held) == len(got.fields) and held:
            return T.TableT(T.record({name: ft.elem for name, ft in held.items()}))
    return c.error(node, "Table wants a list of records, or a record of columns", hint=TABLE_HINT)


def _column_of(c, node, args, arg_types):
    if len(arg_types) != 1 or not isinstance(arg_types[0], ListT):
        return c.error(node, "Column wants one list", hint="Column([1, 2, 3]) * 2")
    return T.ColumnT(arg_types[0].elem)


def _connect_builtin(c, node, args, arg_types):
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


_connect_builtin.ret = T.SOCKET


BUILTINS = {
    "print": _print,
    "Map": _map_of,
    "Set": _set_of,
    "Table": _table_of,
    "Column": _column_of,
    "len": _len,
    "fields": _fields,
    "fail": _fail_builtin,
    "json_of": _json_of_builtin,
    "json_object": _simple([ListT(STR), ListT(JSONT)], JSONT),
    "cell": _simple([], T.CELL),
    "cell_ptr": _simple([T.CELL], T.PTR),
    "cell_str": _simple([T.CELL], OptT(STR)),
    "ptr_of": _simple([NUM], T.PTR),
    "null": _simple([], T.PTR),
    "is_null": _simple([T.PTR], BOOL),
    "range": _range,
    "files": _simple([STR], ListT(STR)),
    "read": _simple([STR], STR),
    "connect": _connect_builtin,
    "serve": _simple([NUM], StreamT(T.SOCKET)),
    "stdin": _simple([], StreamT(STR)),
    "tail": _simple([STR], StreamT(STR)),
    "watch": _simple([STR], StreamT(STR)),
    "json": _simple([STR], JSONT),
    "json_text": _simple([STR], JSONT),
    "image": _simple([STR], IMAGE),
    "rgb": _rgb,
    "colour": _simple([STR], COLOUR),
    "paint": _simple([NUM, NUM, FnT((NUM, NUM), COLOUR)], IMAGE),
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
    "min": _minmax("min"),
    "max": _minmax("max"),
    "abs": _numeric_lift,
    "round": _round_builtin,
    "floor": _numeric_lift,
    "str": _str_of,
    "num": _num_of,
    "ord": _simple([STR], NUM),
    "chr": _simple([NUM], STR),
}

# The return type of every handler whose return does not depend on its
# arguments, so builtins.mt can be checked against the table.
for _name, _ret in {
    "print": NIL, "len": NUM, "fields": ListT(STR), "fail": NIL, "num": NUM,
    "str": STR, "range": ListT(NUM), "rgb": COLOUR, "ess": NUM, "mean": NUM,
    "sd": NUM, "p": NUM, "prob": NUM, "hist": VIEW, "boxplot": VIEW,
    "density": VIEW, "slider": NUM, "json_of": JSONT, "min": NUM, "max": NUM,
    "observe": DistT(BOOL),
}.items():
    BUILTINS[_name].ret = _ret

NAMED_BUILTINS = {"slider", "observe", "connect"}
BUILTIN_DOCS = set(BUILTINS)


#: Names a doc comment may reference beyond the scopes and declared types.
DOC_TARGETS = (
    set(BUILTINS)
    | {name for _, name in SIGNATURES}
    | set(TYPE_NAMES)
    | set(WRAPPERS)
    | KEYWORDS
    | {"list", "where", "to", "near", "within", "@", "~", "??", "&", "|>"}
)
