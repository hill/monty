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
class Closure:
    name: str
    params: list
    body: list
    env: object

    def monty_repr(self) -> str:
        return f"<fn {self.name}({', '.join(self.params)})>"


@dataclass
class Builtin:
    name: str
    fn: object

    def monty_repr(self) -> str:
        return f"<builtin {self.name}>"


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
