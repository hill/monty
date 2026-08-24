"""Marshalling untyped data into monty types. One engine serves as,
as?, validate() and schema-directed ask. A conversion walks the type,
fills defaults, turns absent optionals into missing, refuses silent
coercions, and reports every issue with its path."""

import re

from . import types as T
from .values import MISSING, Duration, JsonValue, pretty

_interp = None


def _pred_interp():
    """A private interpreter for where predicates. Constraints are pure
    expressions over `it` and sibling fields, so a bare environment with
    the builtins is the whole world they may see."""
    global _interp
    if _interp is None:
        from .interp import Interpreter

        _interp = Interpreter()
    return _interp


def eval_pred(pred, scope: dict):
    from .interp import Env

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
    if isinstance(t, T.OptT):
        if value is None or value is MISSING:
            return MISSING, []
        return convert(value, t.inner, path, scope, field)
    if value is None:
        return MISSING, [(path, "missing")]
    if isinstance(t, T.RefinedT):
        out, issues = convert(value, t.base, path, scope, field)
        if issues:
            return out, issues
        label = _field_label(t.label, field)
        pred_scope = {"it": out, **(scope or {})}
        try:
            ok = eval_pred(t.pred, pred_scope)
        except Exception as error:  # noqa: BLE001 - a predicate is arbitrary user code
            message = getattr(error, "message", str(error))
            return out, [(path, f"constraint {label} could not be evaluated ({message})")]
        if ok is not True:
            return out, [(path, f"{pretty(out)} fails {label}")]
        return out, []
    if isinstance(t, T.UnionT):
        for m in t.members:
            got, issues = convert(value, T.LIT_BASE[m.kind], path, scope, field)
            if not issues and got == m.value and isinstance(got, bool) == isinstance(m.value, bool):
                return got, []
        return MISSING, [(path, f"{pretty(value)} is not {T.pretty_type(t)}")]
    if isinstance(t, T.LitT):
        got, issues = convert(value, T.LIT_BASE[t.kind], path, scope, field)
        if not issues and got == t.value and isinstance(got, bool) == isinstance(t.value, bool):
            return got, []
        return MISSING, [(path, f"{pretty(value)} is not {pretty(t.value)}")]
    if t == T.NUM:
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            return MISSING, [(path, f"wanted num, got {pretty(value)}")]
        return float(value), []
    if t == T.STR:
        if not isinstance(value, str):
            return MISSING, [(path, f"wanted str, got {pretty(value)}")]
        return value, []
    if t == T.BOOL:
        if not isinstance(value, bool):
            return MISSING, [(path, f"wanted bool, got {pretty(value)}")]
        return value, []
    if t == T.DUR:
        if isinstance(value, Duration):
            return value, []
        if isinstance(value, (int, float)) and not isinstance(value, bool):
            return Duration(float(value)), []
        return MISSING, [(path, f"wanted dur, got {pretty(value)}")]
    if t == T.JSONT:
        return JsonValue(value), []
    if isinstance(t, T.ListT):
        if not isinstance(value, list):
            return MISSING, [(path, f"wanted a list, got {pretty(value)}")]
        out, issues = [], []
        for i, item in enumerate(value):
            got, item_issues = convert(item, t.elem, f"{path}[{i}]", scope, field)
            out.append(got)
            issues.extend(item_issues)
        return out, issues
    if isinstance(t, T.RecordT):
        return _convert_record(value, t, path)
    return MISSING, [(path, f"cannot convert into {T.pretty_type(t)}")]


def _convert_record(value, t: T.RecordT, path: str):
    if not isinstance(value, dict):
        return MISSING, [(path, f"wanted a record, got {pretty(value)}")]
    defaults = dict(t.defaults)
    out: dict = {}
    issues: list = []
    clean: set = set()
    deferred: list = []  # (name, RefinedT) checked once every sibling is in
    for name, ft in t.fields:
        field_path = _join(path, name)
        checked = ft
        if isinstance(ft, T.RefinedT):
            deferred.append((name, ft))
            checked = ft.base
        if name not in value or value[name] is None or value[name] is MISSING:
            if name in defaults:
                out[name] = defaults[name]
                clean.add(name)
            elif isinstance(ft, T.OptT):
                out[name] = MISSING
                clean.add(name)
            else:
                out[name] = MISSING
                issues.append((field_path, "missing"))
            continue
        got, field_issues = convert(value[name], checked, field_path, None, None)
        out[name] = got
        issues.extend(field_issues)
        if not field_issues:
            clean.add(name)
    broken = bool(issues)
    for name, ft in deferred:
        if name not in clean:
            continue  # its own structural issue already reported
        _, pred_issues = convert(out[name], ft, _join(path, name), dict(out), name)
        if broken:
            # a sibling is already broken; an unevaluable constraint is
            # a consequence, not a second finding
            pred_issues = [(p, m) for p, m in pred_issues if "could not be evaluated" not in m]
        issues.extend(pred_issues)
    return out, issues


def sift(value, t: T.Type):
    """Element-wise conversion of a list. Returns (good, issues): rows
    that fit t, converted and in order, and the issues of the rows that
    do not, with [i] paths. A value that is not a list at all raises."""
    from .errors import MontyError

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
    from .errors import MontyError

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
    from . import ast as A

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
    if isinstance(t, T.ListT):
        return {"type": "array", "items": _field_schema(t.elem)}
    if isinstance(t, T.RecordT):
        return json_schema(t)
    kinds = {T.NUM: "number", T.STR: "string", T.BOOL: "boolean", T.DUR: "number"}
    if t in kinds:
        return {"type": kinds[t]}
    return {}
