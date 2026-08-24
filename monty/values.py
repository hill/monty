from dataclasses import dataclass


class _MissingType:
    _instance = None

    def __new__(cls):
        if cls._instance is None:
            cls._instance = super().__new__(cls)
        return cls._instance

    def monty_repr(self) -> str:
        return "missing"


MISSING = _MissingType()


@dataclass(frozen=True)
class Duration:
    seconds: float

    def monty_repr(self) -> str:
        s = self.seconds
        if s >= 60:
            return f"{int(s // 60)}m{s % 60:g}s"
        return f"{s:g}s"


@dataclass
class JsonValue:
    """Untyped data. It has no fields and no methods; the only door out
    is as, as? or validate."""

    data: object

    def monty_repr(self) -> str:
        d = self.data
        if isinstance(d, dict):
            return f"<json object, {len(d)} fields>"
        if isinstance(d, list):
            return f"<json list, {len(d)} items>"
        kind = {str: "string", bool: "bool", int: "number", float: "number"}.get(type(d), "null")
        return f"<json {kind}>"


@dataclass
class Module:
    """An imported module, reached through its namespace. It reads like a
    record and is deliberately not one: its names cannot be reassigned."""

    name: str
    fields: dict

    def monty_repr(self) -> str:
        return f"<module {self.name}>"


class Stream:
    """A lazy, single-use sequence. A for loop pulls one element at a
    time, so an unbounded source works; take(n) bounds one."""

    def __init__(self, label: str, gen):
        self.label = label
        self.gen = gen

    def __iter__(self):
        return iter(self.gen)

    def m_take(self, n):
        from itertools import islice

        count = int(n)
        return Stream(f"{self.label} take {count}", islice(self.gen, count))

    def monty_repr(self) -> str:
        return f"<stream {self.label}>"


@dataclass
class Closure:
    name: str
    params: list  # parameter names, "" for a destructuring pattern
    body: list
    env: object
    defaults: dict = None  # name -> default expression
    patterns: dict = None  # index -> destructuring pattern

    def monty_repr(self) -> str:
        shown = [p or "{…}" for p in self.params]
        return f"<fn {self.name}({', '.join(shown)})>"


@dataclass
class Builtin:
    name: str
    fn: object

    def monty_repr(self) -> str:
        return f"<builtin {self.name}>"


def pretty_block(v, width: int = 60) -> str:
    """The canonical presentation, wrapped. A record or list whose inline
    form exceeds width breaks across lines, one entry per line, in the
    style monty source is formatted. Json shows its data as JSON."""
    return _block(v, 0, width)


def _block(v, depth: int, width: int) -> str:
    if isinstance(v, JsonValue):
        import json

        text = json.dumps(v.data, indent=2, ensure_ascii=False)
        return text.replace("\n", "\n" + "  " * depth)
    inline = pretty(v)
    if not isinstance(v, (dict, list)) or not v or len(inline) <= width:
        return inline
    pad = "  " * (depth + 1)
    if isinstance(v, dict):
        entries = [f"{pad}{k}: {_block(x, depth + 1, width)}" for k, x in v.items()]
        open_, close = "{", "}"
    else:
        entries = [f"{pad}{_block(x, depth + 1, width)}" for x in v]
        open_, close = "[", "]"
    body = ",\n".join(entries)
    return f"{open_}\n{body},\n{'  ' * depth}{close}"


def pretty(v) -> str:
    if v is None:
        return "()"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, float):
        return f"{int(v)}" if v.is_integer() else f"{v:.6g}"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return f'"{v}"'
    if isinstance(v, list):
        return "[" + ", ".join(pretty(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{" + ", ".join(f"{k}: {pretty(x)}" for k, x in v.items()) + "}"
    if hasattr(v, "monty_repr"):
        return v.monty_repr()
    return repr(v)
