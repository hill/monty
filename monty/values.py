import json
from dataclasses import dataclass

from .errors import MontyError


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


# bool sits before number because a bool is an int in Python, and the
# wider answer would swallow the narrower one.
JSON_KINDS = (
    (type(None), "null"),
    (bool, "bool"),
    ((int, float), "number"),
    (str, "string"),
    (list, "array"),
    (dict, "object"),
)


@dataclass
class JsonValue:
    """Untyped data. It has no fields, and `as` is the door for data whose
    shape a program knows. The methods are for data whose shape it must
    discover, which is what a driver does."""

    data: object

    def monty_repr(self) -> str:
        d = self.data
        if isinstance(d, dict):
            return f"<json object, {len(d)} fields>"
        if isinstance(d, list):
            return f"<json list, {len(d)} items>"
        return f"<json {self.m_kind()}>"

    def m_kind(self) -> str:
        for wanted, name in JSON_KINDS:
            if isinstance(self.data, wanted):
                return name
        raise MontyError(f"cannot say what {pretty(self)} is")

    def m_names(self) -> list:
        if not isinstance(self.data, dict):
            raise MontyError(f"names wants a JSON object, got {pretty(self)}")
        return list(self.data)

    def m_at(self, name):
        if not isinstance(self.data, dict):
            raise MontyError(f"at wants a JSON object, got {pretty(self)}")
        if name not in self.data:
            return MISSING
        return JsonValue(self.data[name])

    def m_items(self) -> list:
        if not isinstance(self.data, list):
            raise MontyError(f"items wants a JSON array, got {pretty(self)}")
        return [JsonValue(item) for item in self.data]

    def m_text(self) -> str:
        def plain(v):
            # A whole number leaves as an integer, matching how monty
            # presents it everywhere else.
            if isinstance(v, float) and v.is_integer():
                return int(v)
            if isinstance(v, dict):
                return {k: plain(x) for k, x in v.items()}
            if isinstance(v, list):
                return [plain(x) for x in v]
            return v

        return json.dumps(plain(self.data), ensure_ascii=False)


@dataclass
class Module:
    """An imported module, reached through its namespace. It reads like a
    record and is deliberately not one: its names cannot be reassigned."""

    name: str
    fields: dict

    def monty_repr(self) -> str:
        return f"<module {self.name}>"


class MontyMap:
    """Keys to values, in the order they were first written.

    A record is a plain Python dict at runtime, so this is a class of its
    own: method dispatch tells a map from a record by type and by nothing
    else. Python hashes true and 1.0 alike, which is safe here because a
    map has one key type and so cannot hold both."""

    def __init__(self, items=None):
        self.items = dict(items or ())

    def __len__(self) -> int:
        return len(self.items)

    def __iter__(self):
        return iter(list(self.items))

    def __contains__(self, key) -> bool:
        return key in self.items

    def __eq__(self, other) -> bool:
        return isinstance(other, MontyMap) and self.items == other.items

    def monty_repr(self) -> str:
        inner = ", ".join(f"{pretty(k)}: {pretty(v)}" for k, v in self.items.items())
        return "Map{" + inner + "}"

    def m_get(self, key):
        return self.items.get(key, MISSING)

    def m_has(self, key) -> bool:
        return key in self.items

    def m_remove(self, key) -> bool:
        return self.items.pop(key, _ABSENT) is not _ABSENT

    def m_keys(self) -> list:
        return list(self.items)

    def m_values(self) -> list:
        return list(self.items.values())


class MontySet:
    """Membership, in the order elements were first added."""

    def __init__(self, items=None):
        self.items = dict.fromkeys(items or ())

    def __len__(self) -> int:
        return len(self.items)

    def __iter__(self):
        return iter(list(self.items))

    def __contains__(self, item) -> bool:
        return item in self.items

    def __eq__(self, other) -> bool:
        return isinstance(other, MontySet) and self.items.keys() == other.items.keys()

    def monty_repr(self) -> str:
        return "Set{" + ", ".join(pretty(x) for x in self.items) + "}"

    def m_add(self, item) -> bool:
        fresh = item not in self.items
        self.items[item] = None
        return fresh

    def m_has(self, item) -> bool:
        return item in self.items

    def m_remove(self, item) -> bool:
        return self.items.pop(item, _ABSENT) is not _ABSENT

    def m_items(self) -> list:
        return list(self.items)


_ABSENT = object()


class Socket:
    """One TCP conversation. send writes exactly its text, lines() reads
    newline-framed text lazily, close ends it. The framing is the
    caller's, monty adds nothing on the wire.

    The byte-exact readers (read, read_line, read_all, read_raw) share
    one buffer, so a program can read a header line and then a counted
    body from the same conversation. lines() keeps its own buffer and
    cannot be mixed with them."""

    def __init__(self, raw, label: str):
        self.raw = raw
        self.label = label
        self.closed = False
        self._buffer = b""
        self._decoder = None

    def m_send(self, text):
        if self.closed:
            raise MontyError("the socket is closed")
        try:
            self.raw.sendall(str(text).encode())
        except OSError as error:
            raise MontyError(f"send to {self.label} failed: {error}") from None

    def m_send_raw(self, data):
        if self.closed:
            raise MontyError("the socket is closed")
        try:
            payload = bytes(int(v) for v in data)
        except ValueError:
            raise MontyError("send_raw wants numbers from 0 to 255") from None
        try:
            self.raw.sendall(payload)
        except OSError as error:
            raise MontyError(f"send to {self.label} failed: {error}") from None

    def _fill(self) -> bool:
        """Pull one chunk into the shared buffer. False means EOF."""
        try:
            chunk = self.raw.recv(4096)
        except TimeoutError:
            wait = self.raw.gettimeout()
            raise MontyError(
                f"{self.label} sent nothing for {Duration(wait).monty_repr()}"
            ) from None
        except OSError as error:
            if self.closed:
                return False
            raise MontyError(f"read from {self.label} failed: {error}") from None
        if not chunk:
            return False
        self._buffer += chunk
        return True

    def _decode(self, data: bytes) -> str:
        import codecs

        if self._decoder is None:
            self._decoder = codecs.getincrementaldecoder("utf-8")("replace")
        return self._decoder.decode(data)

    def m_read_line(self):
        while b"\n" not in self._buffer:
            if not self._fill():
                if not self._buffer:
                    return MISSING
                line, self._buffer = self._buffer, b""
                return self._decode(line).rstrip("\r")
        line, _, self._buffer = self._buffer.partition(b"\n")
        return self._decode(line.rstrip(b"\r"))

    def m_read(self, n):
        want = int(n)
        while len(self._buffer) < want:
            if not self._fill():
                raise MontyError(
                    f"{self.label} closed after {len(self._buffer)} of {want} bytes"
                )
        data, self._buffer = self._buffer[:want], self._buffer[want:]
        return self._decode(data)

    def m_read_all(self):
        while self._fill():
            pass
        data, self._buffer = self._buffer, b""
        return self._decode(data)

    def m_read_raw(self, n):
        want = int(n)
        while len(self._buffer) < want:
            if not self._fill():
                raise MontyError(
                    f"{self.label} closed after {len(self._buffer)} of {want} bytes"
                )
        data, self._buffer = self._buffer[:want], self._buffer[want:]
        return [float(b) for b in data]

    def m_lines(self, idle=None):

        wait = idle.seconds if isinstance(idle, Duration) else idle

        def gen():
            buffer = b""
            while True:
                try:
                    self.raw.settimeout(wait)
                    chunk = self.raw.recv(4096)
                except TimeoutError:
                    raise MontyError(
                        f"{self.label} sent nothing for {Duration(wait).monty_repr()}"
                    ) from None
                except OSError as error:
                    if self.closed:
                        return
                    raise MontyError(f"read from {self.label} failed: {error}") from None
                if not chunk:
                    if buffer:
                        yield buffer.decode(errors="replace")
                    return
                buffer += chunk
                while b"\n" in buffer:
                    line, _, buffer = buffer.partition(b"\n")
                    yield line.decode(errors="replace").rstrip("\r")

        return Stream(f"lines {self.label}", gen())

    def m_close(self):
        self.closed = True
        try:
            self.raw.close()
        except OSError:
            pass

    def monty_repr(self) -> str:
        return f"<socket {self.label}>"


class Stream:
    """A lazy, single-use sequence. A for loop pulls one element at a
    time, so an unbounded source works; take(n) bounds one."""

    def __init__(self, label: str, gen):
        self.label = label
        self.gen = gen

    def __iter__(self):
        return iter(self.gen)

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


def string_source(value: str) -> str:
    """A string literal as the lexer reads it back. json.dumps covers the
    C escapes; ${ must not re-lex as an interpolation, so it leaves as \\${."""
    return json.dumps(value, ensure_ascii=False).replace("${", "\\${")


def number_text(v: float) -> str:
    """A number someone typed comes back as typed. One that arithmetic
    filled with noise keeps six significant digits and never fewer than
    two decimals, so a sampled mean reads as 2911.25 and a sum of prices
    as 1234567.9 rather than 1.23457e+06. Twelve significant digits is
    the line between the two, because float noise always runs to
    sixteen."""
    if v.is_integer():
        return str(int(v))
    text = repr(v)
    digits = text.split("e")[0].replace(".", "").replace("-", "").lstrip("0")
    if len(digits) <= 12:
        return text
    if abs(v) < 1:
        return f"{v:.6g}"
    decimals = max(6 - len(str(int(abs(v)))), 2)
    return f"{v:.{decimals}f}".rstrip("0")


def pretty(v) -> str:
    if v is None:
        return "()"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, float):
        return number_text(v)
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return string_source(v)
    if isinstance(v, tuple):
        return "(" + ", ".join(pretty(x) for x in v) + ")"
    if isinstance(v, list):
        return "[" + ", ".join(pretty(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{" + ", ".join(f"{k}: {pretty(x)}" for k, x in v.items()) + "}"
    if hasattr(v, "monty_repr"):
        return v.monty_repr()
    return repr(v)
