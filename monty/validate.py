"""Marshalling untyped data into monty types. One engine serves as,
as?, validate() and schema-directed ask. A conversion walks the type,
fills defaults, turns absent optionals into missing, refuses silent
coercions, and reports every issue with its path."""

import re

from . import ast as A
from . import types as T
from .errors import MontyError
from .table import Column, Table, pack
from .values import MISSING, Duration, JsonValue, MontyMap, pretty

_interp = None


def _pred_interp():
    """A private interpreter for where predicates. Constraints are pure
    expressions over `it` and sibling fields, so a bare environment with
    the builtins is the whole world they may see."""
    global _interp
    if _interp is None:
        from .interp import Interpreter  # the interpreter validates through this module

        _interp = Interpreter()
    return _interp


def eval_pred(pred, scope: dict):
    from .interp import Env  # the interpreter validates through this module

    interp = _pred_interp()
    env = Env(interp.globals)
    for name, value in scope.items():
        env.declare(name, value)
    return interp.eval(pred, env)


def _join(path: str, part: str) -> str:
    return f"{path}.{part}" if path else part


def _field_label(pred_label: str, field: str | None) -> str:
    """Render `it >= 0` as `total >= 0` in a field's issue, the way the
    author would say it."""
    if field is None:
        return pred_label
    return re.sub(r"\bit\b", field, pred_label)


def convert(value, t: T.Type, path: str = "", scope: dict | None = None, field: str | None = None):
    """Convert value into type t. Returns (converted, issues) where
    issues is a list of (path, message). converted is meaningful only
    when issues is empty."""
    if isinstance(value, JsonValue):
        value = value.data
    # An optional decides before anything else, because absence is a
    # value it accepts rather than a failure to report.
    if isinstance(t, T.OptT):
        if value is None or value is MISSING:
            return MISSING, []
        return convert(value, t.inner, path, scope, field)
    if value is None:
        return MISSING, [(path, "missing")]
    shaped = _BY_SHAPE.get(type(t))
    if shaped is not None:
        return shaped(value, t, path, scope, field)
    primitive = _BY_TYPE.get(t)
    if primitive is not None:
        return primitive(value, path)
    return MISSING, [(path, f"cannot convert into {T.pretty_type(t)}")]


# ---- the primitives --------------------------------------------------


def _to_num(value, path: str):
    # bool is an int in Python, so true would otherwise arrive as 1.0.
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return MISSING, [(path, f"wanted num, got {pretty(value)}")]
    return float(value), []


def _to_str(value, path: str):
    if not isinstance(value, str):
        return MISSING, [(path, f"wanted str, got {pretty(value)}")]
    return value, []


def _to_bool(value, path: str):
    if not isinstance(value, bool):
        return MISSING, [(path, f"wanted bool, got {pretty(value)}")]
    return value, []


def _to_dur(value, path: str):
    if isinstance(value, Duration):
        return value, []
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return Duration(float(value)), []
    return MISSING, [(path, f"wanted dur, got {pretty(value)}")]


def _to_json(value, path: str):
    return JsonValue(value), []


# ---- the shapes ------------------------------------------------------


def _to_refined(value, t: T.RefinedT, path: str, scope, field):
    out, issues = convert(value, t.base, path, scope, field)
    if issues:
        return out, issues
    label = _field_label(t.label, field)
    try:
        ok = eval_pred(t.pred, {"it": out, **(scope or {})})
    except Exception as error:  # noqa: BLE001 - a predicate is arbitrary user code
        message = getattr(error, "message", str(error))
        return out, [(path, f"constraint {label} could not be evaluated ({message})")]
    if ok is not True:
        return out, [(path, f"{pretty(out)} fails {label}")]
    return out, []


def _is_literal(got, want) -> bool:
    # bool is an int in Python, so 1 equals true without the second test.
    return got == want and isinstance(got, bool) == isinstance(want, bool)


def _to_union(value, t: T.UnionT, path: str, scope, field):
    for m in t.members:
        got, issues = convert(value, T.LIT_BASE[m.kind], path, scope, field)
        if not issues and _is_literal(got, m.value):
            return got, []
    return MISSING, [(path, f"{pretty(value)} is not {T.pretty_type(t)}")]


def _to_lit(value, t: T.LitT, path: str, scope, field):
    got, issues = convert(value, T.LIT_BASE[t.kind], path, scope, field)
    if not issues and _is_literal(got, t.value):
        return got, []
    return MISSING, [(path, f"{pretty(value)} is not {pretty(t.value)}")]


def _to_list(value, t: T.ListT, path: str, scope, field):
    if not isinstance(value, list):
        return MISSING, [(path, f"wanted a list, got {pretty(value)}")]
    out, issues = [], []
    for i, item in enumerate(value):
        got, item_issues = convert(item, t.elem, f"{path}[{i}]", scope, field)
        out.append(got)
        issues.extend(item_issues)
    return out, issues


def table_rows(value):
    """The rows of a table however it was written down, as a list of
    records or as a record of equal columns, or None for anything else."""
    if isinstance(value, Table):
        return list(value)
    if (
        isinstance(value, dict)
        and all(isinstance(c, list) for c in value.values())
        and len({len(c) for c in value.values()}) == 1
    ):
        return [dict(zip(value, row)) for row in zip(*value.values())]
    return value if isinstance(value, list) else None


def _to_table(value, t: T.TableT, path: str, scope, field):
    rows = table_rows(value)
    if rows is None:
        return MISSING, [(path, "wanted a list of rows, or an object of columns of one length")]
    out, issues = _to_list(rows, t, path, scope, field)
    if issues:
        return MISSING, issues
    made = Table.of_rows(out)
    made.wanted = {name for name, _ in t.elem.fields}
    return made, []


def _to_quantity(value, t: T.QuantityT, path: str, scope, field):
    return _to_num(value, path)


def _to_column(value, t: T.ColumnT, path: str, scope, field):
    items = list(value) if isinstance(value, Column) else value
    out, issues = _to_list(items, t, path, scope, field)
    return Column(pack(out)) if not issues else MISSING, issues


def _to_map(value, t: T.MapT, path: str, scope, field):
    """An object whose keys are data, where a record's are known ahead."""
    if isinstance(value, MontyMap):
        value = value.items
    if not isinstance(value, dict):
        return MISSING, [(path, f"wanted an object, got {pretty(value)}")]
    out, issues = {}, []
    for name, item in value.items():
        key, key_issues = convert(name, t.key, _join(path, str(name)))
        got, item_issues = convert(item, t.value, _join(path, str(name)))
        out[key] = got
        issues.extend(key_issues + item_issues)
    return MontyMap(out), issues


def _to_record(value, t: T.RecordT, path: str, scope=None, field=None):
    """A record is its own scope. Its predicates read its own fields, so
    an enclosing scope and field name stop here."""
    if not isinstance(value, dict):
        return MISSING, [(path, f"wanted a record, got {pretty(value)}")]
    defaults = dict(t.defaults)
    out: dict = {}
    issues: list = []
    clean: set = set()
    deferred: list = []  # (name, RefinedT) checked once every sibling is in
    for name, ft in t.fields:
        if isinstance(ft, T.RefinedT):
            deferred.append((name, ft))
        got, field_issues = _to_field(value, name, ft, defaults, _join(path, name))
        out[name] = got
        issues.extend(field_issues)
        if not field_issues:
            clean.add(name)
    issues.extend(_deferred_issues(out, deferred, path, clean, broken=bool(issues)))
    return out, issues


def _to_field(value: dict, name: str, ft: T.Type, defaults: dict, path: str):
    """One field, its own where predicate left for later. A predicate may
    read a sibling, so it cannot run until every sibling is in."""
    if name not in value or value[name] is None or value[name] is MISSING:
        if name in defaults:
            return defaults[name], []
        if isinstance(ft, T.OptT):
            return MISSING, []
        return MISSING, [(path, "missing")]
    checked = ft.base if isinstance(ft, T.RefinedT) else ft
    return convert(value[name], checked, path, None, None)


def _deferred_issues(out: dict, deferred: list, path: str, clean: set, broken: bool) -> list:
    issues: list = []
    for name, ft in deferred:
        if name not in clean:
            continue  # its own structural issue is already reported
        _, pred_issues = convert(out[name], ft, _join(path, name), dict(out), name)
        if broken:
            # a sibling is already broken; an unevaluable constraint is
            # a consequence, not a second finding
            pred_issues = [(p, m) for p, m in pred_issues if "could not be evaluated" not in m]
        issues.extend(pred_issues)
    return issues


_BY_SHAPE = {
    T.RefinedT: _to_refined,
    T.UnionT: _to_union,
    T.LitT: _to_lit,
    T.ListT: _to_list,
    T.MapT: _to_map,
    T.TableT: _to_table,
    T.ColumnT: _to_column,
    T.QuantityT: _to_quantity,
    T.RecordT: _to_record,
}

_BY_TYPE = {T.NUM: _to_num, T.STR: _to_str, T.BOOL: _to_bool, T.DUR: _to_dur, T.JSONT: _to_json}


def sift(value, t: T.Type):
    """Element-wise conversion of a list. Returns (good, issues): rows
    that fit t, converted and in order, and the issues of the rows that
    do not, with [i] paths. A value that is not a list at all raises."""
    if isinstance(value, JsonValue):
        value = value.data
    if not isinstance(value, list):
        raise MontyError(f"as each wants a list of rows, got {pretty(value)}")
    good: list = []
    issues: list = []
    for i, row in enumerate(value):
        out, row_issues = convert(row, t, f"[{i}]")
        if row_issues:
            issues.extend(row_issues)
        else:
            good.append(out)
    return good, issues


def conversion_error(value, t: T.Type, issues: list, source: str, type_name: str, line: int):
    if len(source) > 40:
        source = source[:37] + "..."
    lines = [f"{source} does not fit {type_name}"]
    lines.extend(f"  {path or '$'}: {message}" for path, message in issues)
    return MontyError("\n".join(lines), line)


def json_schema(t: T.RecordT) -> dict:
    """Project a record type onto JSON Schema for schema-directed model
    output. Enums, bounds, defaults and required fields travel; anything
    the projection cannot express still runs at the boundary."""
    props: dict = {}
    required: list = []
    defaults = dict(t.defaults)
    for name, ft in t.fields:
        optional = isinstance(ft, T.OptT) or name in defaults
        schema = _field_schema(ft.inner if isinstance(ft, T.OptT) else ft)
        if name in defaults:
            default = defaults[name]
            schema["default"] = default.seconds if isinstance(default, Duration) else default
        props[name] = schema
        if not optional:
            required.append(name)
    return {"type": "object", "properties": props, "required": required}


_BOUNDS = {">=": "minimum", ">": "exclusiveMinimum", "<=": "maximum", "<": "exclusiveMaximum"}


def _field_schema(t: T.Type) -> dict:
    if isinstance(t, T.RefinedT):
        schema = _field_schema(t.base)
        pred = t.pred
        if (
            isinstance(pred, A.Binary)
            and pred.op in _BOUNDS
            and isinstance(pred.left, A.Name)
            and pred.left.ident == "it"
            and isinstance(pred.right, A.Num)
        ):
            schema[_BOUNDS[pred.op]] = pred.right.value
        return schema
    if isinstance(t, T.UnionT):
        return {"enum": [m.value for m in t.members]}
    if isinstance(t, T.LitT):
        return {"const": t.value}
    if isinstance(t, T.QuantityT):
        return {"type": "number", "description": f"in {T.pretty_type(t)[4:-1]}"}
    if isinstance(t, T.ListT):
        return {"type": "array", "items": _field_schema(t.elem)}
    if isinstance(t, T.RecordT):
        return json_schema(t)
    kinds = {T.NUM: "number", T.STR: "string", T.BOOL: "boolean", T.DUR: "number"}
    if t in kinds:
        return {"type": kinds[t]}
    return {}
