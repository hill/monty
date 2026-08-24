"""The native half of monty's sqlite package: a binding to libsqlite3.

This sits where CPython's _sqlite3 extension sits. It calls the SQLite C
API directly — sqlite3_open_v2, prepare_v2, step, column_*, bind_* — and
does not go through Python's own sqlite3 module. SQLite is separate
software; this file is monty's binding to it.

Binding it ourselves buys three things beyond independence. Integer
precision is checked at the C boundary, where the exact int64 is still
available. Transactions are explicit BEGIN/COMMIT, with none of the
implicit-transaction behaviour a DB-API driver layers on top. And a
cursor really does stream: rows() steps one row at a time rather than
fetching them all.

Every name here answers a `native` declaration in sqlite.mt, which is the
source of truth for types, so the checker never imports this file.
"""

import ctypes
import ctypes.util

from monty.errors import MontyError
from monty.values import MISSING, JsonValue, Stream

OK, ROW, DONE = 0, 100, 101
OPEN_READWRITE, OPEN_CREATE = 0x02, 0x04
INTEGER, FLOAT, TEXT, BLOB, NULL = 1, 2, 3, 4, 5
TRANSIENT = ctypes.c_void_p(-1)  # tells SQLite to copy the bound bytes

# Above this a float cannot represent every integer, so a SQLite INTEGER
# would arrive silently wrong. Monty has one numeric type, so the honest
# thing is to refuse rather than round. Binding the C API ourselves is
# what makes this check exact: the int64 is still intact here.
SAFE_INTEGER = 2**53


def _library():
    name = ctypes.util.find_library("sqlite3")
    if name is None:
        raise MontyError(
            "libsqlite3 is not installed",
            hint="install sqlite3, or your platform's libsqlite3 package",
        )
    lib = ctypes.CDLL(name)
    p, i, i64, d, c = (
        ctypes.c_void_p,
        ctypes.c_int,
        ctypes.c_int64,
        ctypes.c_double,
        ctypes.c_char_p,
    )
    for fn, args, ret in (
        ("sqlite3_open_v2", (c, ctypes.POINTER(p), i, c), i),
        ("sqlite3_close_v2", (p,), i),
        ("sqlite3_errmsg", (p,), c),
        ("sqlite3_prepare_v2", (p, c, i, ctypes.POINTER(p), ctypes.POINTER(c)), i),
        ("sqlite3_step", (p,), i),
        ("sqlite3_reset", (p,), i),
        ("sqlite3_clear_bindings", (p,), i),
        ("sqlite3_finalize", (p,), i),
        ("sqlite3_column_count", (p,), i),
        ("sqlite3_column_name", (p, i), c),
        ("sqlite3_column_type", (p, i), i),
        ("sqlite3_column_int64", (p, i), i64),
        ("sqlite3_column_double", (p, i), d),
        ("sqlite3_column_text", (p, i), c),
        ("sqlite3_bind_parameter_count", (p,), i),
        ("sqlite3_bind_parameter_name", (p, i), c),
        ("sqlite3_bind_parameter_index", (p, c), i),
        ("sqlite3_bind_int64", (p, i, i64), i),
        ("sqlite3_bind_double", (p, i, d), i),
        ("sqlite3_bind_text", (p, i, c, i, p), i),
        ("sqlite3_bind_null", (p, i), i),
        ("sqlite3_changes", (p,), i),
        ("sqlite3_last_insert_rowid", (p,), i64),
        ("sqlite3_libversion", (), c),
    ):
        handle = getattr(lib, fn)
        handle.argtypes = args
        handle.restype = ret
    return lib


_LIB = None


def _lib():
    global _LIB
    if _LIB is None:
        _LIB = _library()
    return _LIB


class Db:
    """An open database. Opaque to monty: it has no fields and no methods,
    and every operation is a function in the package that takes one."""

    def __init__(self, path: str):
        self.path = path
        self.handle = ctypes.c_void_p()
        rc = _lib().sqlite3_open_v2(
            path.encode(),
            ctypes.byref(self.handle),
            OPEN_READWRITE | OPEN_CREATE,
            None,
        )
        if rc != OK:
            raise MontyError(f"cannot open {path}: {self._message()}")
        # How many transactions are open, so a nested one joins the
        # outer rather than issuing a second BEGIN.
        self.depth = 0

    def _message(self) -> str:
        text = _lib().sqlite3_errmsg(self.handle)
        return text.decode() if text else "unknown error"

    def check(self, rc: int, sql: str | None = None):
        if rc not in (OK, ROW, DONE):
            hint = sql.strip().splitlines()[0] if sql else None
            raise MontyError(self._message(), hint=hint)
        return rc

    def monty_repr(self) -> str:
        return f"<db {self.path}>"


def _require(db) -> Db:
    if not isinstance(db, Db):
        raise MontyError("this wants an open database")
    if db.handle is None:
        raise MontyError("this database is closed")
    return db


class _Statement:
    """One prepared statement, finalised however it ends."""

    def __init__(self, db: Db, sql: str):
        self.db = db
        self.sql = sql
        self.handle = ctypes.c_void_p()
        tail = ctypes.c_char_p()
        encoded = sql.encode()
        db.check(
            _lib().sqlite3_prepare_v2(
                db.handle, encoded, len(encoded), ctypes.byref(self.handle), ctypes.byref(tail)
            ),
            sql,
        )
        if not self.handle:
            raise MontyError("this statement is empty", hint=sql.strip()[:60])
        self.rest = tail.value.decode() if tail.value else ""

    def bind(self, params):
        """Bind named parameters from a monty record. Every parameter the
        statement declares must be supplied, and every field supplied must
        be one the statement declares."""
        if not isinstance(params, dict):
            raise MontyError("parameters bind through a record, as in {id: 1}")
        wanted = {}
        for index in range(1, _lib().sqlite3_bind_parameter_count(self.handle) + 1):
            raw = _lib().sqlite3_bind_parameter_name(self.handle, index)
            if raw is None:
                raise MontyError(
                    "this statement uses a positional parameter",
                    hint="monty binds by name, as in :id",
                )
            wanted[raw.decode()[1:]] = index
        for name in params:
            if name not in wanted:
                raise MontyError(f"this statement has no parameter {name!r}")
        for name, index in wanted.items():
            if name not in params:
                raise MontyError(f"missing parameter {name!r}")
            self._bind_one(index, params[name])

    def _bind_one(self, index: int, value):
        lib = _lib()
        if value is MISSING or value is None:
            self.db.check(lib.sqlite3_bind_null(self.handle, index))
        elif isinstance(value, bool) or (
            isinstance(value, float) and value.is_integer()
        ):
            self.db.check(lib.sqlite3_bind_int64(self.handle, index, int(value)))
        elif isinstance(value, (int, float)):
            self.db.check(lib.sqlite3_bind_double(self.handle, index, float(value)))
        elif isinstance(value, str):
            encoded = value.encode()
            self.db.check(
                lib.sqlite3_bind_text(
                    self.handle, index, encoded, len(encoded), TRANSIENT
                )
            )
        else:
            raise MontyError(f"cannot bind {type(value).__name__} as a parameter")

    def step(self) -> bool:
        """Advance one row. True while a row is available."""
        return self.db.check(_lib().sqlite3_step(self.handle), self.sql) == ROW

    def row(self) -> dict:
        lib = _lib()
        out = {}
        for i in range(lib.sqlite3_column_count(self.handle)):
            name = lib.sqlite3_column_name(self.handle, i).decode()
            out[name] = self._column(name, i)
        return out

    def _column(self, name: str, i: int):
        lib = _lib()
        kind = lib.sqlite3_column_type(self.handle, i)
        if kind == NULL:
            return MISSING
        if kind == INTEGER:
            value = lib.sqlite3_column_int64(self.handle, i)
            if abs(value) > SAFE_INTEGER:
                raise MontyError(
                    f"{name} holds {value}, which monty cannot represent exactly",
                    hint="monty has one numeric type; select the column as text",
                )
            return float(value)
        if kind == FLOAT:
            return lib.sqlite3_column_double(self.handle, i)
        if kind == TEXT:
            text = lib.sqlite3_column_text(self.handle, i)
            return text.decode() if text else ""
        raise MontyError(
            f"{name} holds a blob, which monty has no type for",
            hint=f"select hex({name}) instead",
        )

    def reset(self):
        lib = _lib()
        lib.sqlite3_reset(self.handle)
        lib.sqlite3_clear_bindings(self.handle)

    def close(self):
        if self.handle:
            _lib().sqlite3_finalize(self.handle)
            self.handle = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def _run(db: Db, sql: str, params=None):
    """Prepare, bind, and step a statement to completion."""
    with _Statement(db, sql) as statement:
        statement.bind({} if params is None else params)
        while statement.step():
            pass


# The declarations in sqlite.mt answer to the names below.


def open(path):
    return Db(str(path))


def close(db):
    db = _require(db)
    _lib().sqlite3_close_v2(db.handle)
    db.handle = None


def query(db, sql, params):
    db = _require(db)
    with _Statement(db, sql) as statement:
        statement.bind(params)
        rows = []
        while statement.step():
            rows.append(statement.row())
        return JsonValue(rows)


def one(db, sql, params):
    db = _require(db)
    with _Statement(db, sql) as statement:
        statement.bind(params)
        return JsonValue(statement.row()) if statement.step() else MISSING


def rows(db, sql, params):
    """A real cursor: it steps one row per pull, so a large table is never
    materialised. The statement is finalised when the stream is drained."""
    db = _require(db)
    statement = _Statement(db, sql)
    statement.bind(params)

    def pull():
        try:
            while statement.step():
                yield JsonValue(statement.row())
        finally:
            statement.close()

    return Stream(f"rows of {sql.strip().splitlines()[0]}", pull())


def execute(db, sql, params):
    db = _require(db)
    _run(db, sql, params)
    return float(max(_lib().sqlite3_changes(db.handle), 0))


def script(db, sql):
    """Run every statement in a block of SQL, which is how a migration
    arrives. prepare_v2 hands back the unconsumed tail, so this walks it."""
    db = _require(db)
    remaining = sql
    while remaining.strip():
        with _Statement(db, remaining) as statement:
            statement.bind({})
            while statement.step():
                pass
            remaining = statement.rest


def insert_all(db, table, rows):
    """Prepare once and step per row, the point of a batch insert."""
    db = _require(db)
    if not rows:
        return 0.0
    shape = list(rows[0])
    for row in rows:
        if list(row) != shape:
            raise MontyError("every row in insert_all must have the same fields")
    columns = ", ".join(f'"{name}"' for name in shape)
    holes = ", ".join(f":{name}" for name in shape)
    with _Statement(db, f'insert into "{table}" ({columns}) values ({holes})') as statement:
        for row in rows:
            statement.reset()
            statement.bind(row)
            while statement.step():
                pass
    return float(len(rows))


def transaction(interpreter, line, db, body):
    """Run a monty closure inside a transaction, rolling back if it fails.

    This is the one operation that calls back into monty, and it is why a
    native function may take the interpreter: with no `try` in the
    language, a callback is the only place a rollback can live.
    """
    db = _require(db)
    outermost = db.depth == 0
    if outermost:
        _run(db, "begin")
    db.depth += 1
    try:
        interpreter.call(body, [], {}, line)
    except Exception:
        db.depth -= 1
        if outermost:
            _run(db, "rollback")
        raise
    db.depth -= 1
    if outermost:
        _run(db, "commit")


transaction.wants_interpreter = True


def version():
    return _lib().sqlite3_libversion().decode()
