"""Struct of arrays. A Table holds one buffer per field where a list of
records holds one dict per row, and a Column is one of those buffers.

A column of numbers is packed doubles, so it costs eight bytes a value and
a C library can read it without a copy. Anything else is a plain list."""

import math
from array import array

from .errors import MontyError
from .values import is_number, pretty

# A presentation is read by a person or an agent, and neither can use the
# ten thousandth value. rows() and list() print in full.
SHOWN = 12
HEAD = 6


def pack(values):
    """The tightest buffer that holds these values. A number that may be
    missing has no packed form, so that column stays a list."""
    values = values if isinstance(values, list) else list(values)
    return array("d", values) if values and all(map(is_number, values)) else values


def _preview(data) -> str:
    if len(data) <= SHOWN:
        return "[" + ", ".join(pretty(v) for v in data) + "]"
    head = ", ".join(pretty(v) for v in data[:HEAD])
    return f"[{head}, ... {len(data) - HEAD} more]"


class Column:
    """One field of every row. It never changes, so it may share its
    buffer with the table it was read from."""

    def __init__(self, data):
        self.data = data

    def __len__(self) -> int:
        return len(self.data)

    def __iter__(self):
        return iter(self.data)

    def monty_repr(self) -> str:
        return f"Column{_preview(self.data)}"


class Table:
    """Rows of one record type, stored a field at a time."""

    def __init__(self, columns: dict | None = None):
        self.columns = columns or {}
        self.wanted = None  # the declared fields, for a table built empty
        self._lent = set()  # fields whose buffer a Column also holds

    @classmethod
    def of_rows(cls, rows: list) -> "Table":
        if not rows:
            return cls()
        return cls({name: pack([row[name] for row in rows]) for name in rows[0]})

    @classmethod
    def of_columns(cls, columns: dict, line: int | None = None) -> "Table":
        same_length(columns, line)
        return cls(
            {n: c.data[:] if isinstance(c, Column) else pack(c) for n, c in columns.items()}
        )

    def __len__(self) -> int:
        return len(next(iter(self.columns.values()), ()))

    def __iter__(self):
        names = tuple(self.columns)
        for values in zip(*self.columns.values()):
            yield dict(zip(names, values))

    def __eq__(self, other) -> bool:
        if not isinstance(other, Table) or len(self) != len(other):
            return False
        if not len(self):
            return True
        return self.columns.keys() == other.columns.keys() and all(
            list(data) == list(other.columns[name]) for name, data in self.columns.items()
        )

    __hash__ = None

    def monty_repr(self) -> str:
        inner = ", ".join(f"{n}: {_preview(d)}" for n, d in self.columns.items())
        return "Table{" + inner + "}"

    def column(self, name: str) -> Column:
        if name not in self.columns:
            return Column([])  # nothing has been pushed, so no field is known yet
        self._lent.add(name)
        return Column(self.columns[name])

    def row(self, i: int) -> dict:
        return {name: data[i] for name, data in self.columns.items()}

    def _own(self, name: str):
        """This field's buffer, safe to write into. One lent to a Column is
        copied first, which is what lets a Column promise not to change."""
        if name in self._lent:
            self.columns[name] = self.columns[name][:]
            self._lent.discard(name)
        return self.columns[name]

    def put(self, name: str, i: int, value) -> None:
        data = self._own(name)
        try:
            data[i] = value
        except TypeError:  # a packed column receiving its first missing
            self.columns[name] = list(data)
            self.columns[name][i] = value

    def put_row(self, i: int, row: dict) -> None:
        for name in self.columns:
            self.put(name, i, row[name])

    def put_column(self, name: str, values, line: int) -> None:
        if len(values) != len(self):
            raise MontyError(
                f"the table has {len(self)} rows and the new {name!r} has {len(values)}", line
            )
        self.columns[name] = values.data[:] if isinstance(values, Column) else pack(values)
        self._lent.discard(name)

    def push(self, row: dict) -> None:
        if not self.columns:
            names = [n for n in row if self.wanted is None or n in self.wanted]
            self.columns = {name: pack([row[name]]) for name in names}
            return
        for name in self.columns:
            data = self._own(name)
            try:
                data.append(row[name])
            except TypeError:
                self.columns[name] = [*data, row[name]]

    def part(self, pick) -> "Table":
        """A new table from the same selection of every column."""
        out = Table({name: pick(data) for name, data in self.columns.items()})
        out.wanted = self.wanted
        return out

    def at(self, spots: list) -> "Table":
        return self.part(lambda data: gather(data, spots))


def gather(data, spots):
    picked = [data[i] for i in spots]
    return array("d", picked) if isinstance(data, array) else picked


def same_length(columns: dict, line: int | None) -> None:
    lengths = {name: len(c) for name, c in columns.items()}
    if len(set(lengths.values())) > 1:
        shown = ", ".join(f"{name} has {n}" for name, n in lengths.items())
        raise MontyError(f"a table's columns must be the same length, {shown}", line)


def spots(mask: Column, size: int, line: int) -> list:
    """The positions a column picks. One of bools keeps the rows where it
    is true, and one of numbers names the rows, in any order, repeats and
    all. An empty one picks nothing either way."""
    if len(mask) and not isinstance(mask.data[0], bool):
        return [_spot(value, size, line) for value in mask.data]
    if len(mask) != size:
        raise MontyError(f"the mask has {len(mask)} values for {size} rows", line)
    return [i for i, keep in enumerate(mask.data) if keep]


def _spot(value, size: int, line: int) -> int:
    if not float(value).is_integer() or not -size <= value < size:
        raise MontyError(f"index {pretty(value)} out of range for length {size}", line)
    return int(value)


def lift(f, left, right, line: int) -> Column:
    """f over each pair of values, a lone value paired with every one."""
    if isinstance(left, Column) and isinstance(right, Column):
        if len(left) != len(right):
            raise MontyError(
                f"the columns differ in length, {len(left)} and {len(right)}", line
            )
        return Column(pack(list(map(f, left.data, right.data))))
    if isinstance(left, Column):
        return Column(pack([f(x, right) for x in left.data]))
    return Column(pack([f(left, x) for x in right.data]))


def packed(value) -> bool:
    """Whether a side of an operator is nothing but doubles, in which case
    Python's own operator can run over it with no checks per value."""
    return isinstance(value.data, array) if isinstance(value, Column) else is_number(value)


def make_table(source=None) -> Table:
    if source is None:
        return Table()
    if isinstance(source, dict):
        return Table.of_columns(source)
    return Table.of_rows(source)


def make_column(items) -> Column:
    return Column(pack(items[:]))


# The methods, in the shape interp.py's list methods have.


def _rows(interp, t, name, args, kwargs, line):
    return list(t)


def _push(interp, t, name, args, kwargs, line):
    t.push(args[0])


def _map(interp, target, name, args, kwargs, line):
    return Column(pack([interp.call(args[0], [x], {}, line) for x in target]))


def _filter(interp, t, name, args, kwargs, line):
    return t.at([i for i, row in enumerate(t) if interp.call(args[0], [row], {}, line)])


def _with(interp, t, name, args, kwargs, line):
    out = t.part(lambda data: data[:])
    for field, values in kwargs.items():
        if t.columns:
            out.put_column(field, values, line)
        else:
            out.columns[field] = pack(list(values))
    return out


def _count(value, name: str, least: int, line: int) -> int:
    if not float(value).is_integer() or value < least:
        raise MontyError(f"{name} wants a whole number of at least {least}, got {pretty(value)}", line)
    return int(value)


def _take(interp, t, name, args, kwargs, line):
    n = _count(args[0], name, 0, line)
    return t.part(lambda data: data[:n] if name == "take" else data[n:])


def _runs(interp, t, name, args, kwargs, line):
    size = _count(args[0], name, 1, line)
    last, step = (len(t) - size + 1, 1) if name == "windows" else (len(t), size)
    return [t.part(lambda data, at=at: data[at : at + size]) for at in range(0, last, step)]


def _list(interp, c, name, args, kwargs, line):
    return list(c.data)


def _sum(interp, c, name, args, kwargs, line):
    return math.fsum(c.data)


def _mean(interp, c, name, args, kwargs, line):
    if not len(c):
        raise MontyError("an empty column has no mean", line)
    return math.fsum(c.data) / len(c)


def _sd(interp, c, name, args, kwargs, line):
    if len(c) < 2:
        raise MontyError(f"sd wants at least 2 values, got {len(c)}", line)
    centre = math.fsum(c.data) / len(c)
    return math.sqrt(math.fsum((x - centre) ** 2 for x in c.data) / (len(c) - 1))


def _any(interp, c, name, args, kwargs, line):
    return any(c.data)


def _all(interp, c, name, args, kwargs, line):
    return all(c.data)


def _tally(interp, c, name, args, kwargs, line):
    return float(sum(1 for x in c.data if x))


TABLE_BODIES = {
    "rows": _rows, "push": _push, "map": _map, "filter": _filter, "with": _with,
    "take": _take, "drop": _take, "windows": _runs, "chunk": _runs,
}

COLUMN_BODIES = {
    "list": _list, "map": _map, "sum": _sum, "mean": _mean, "sd": _sd,
    "any": _any, "all": _all, "count": _tally,
}

