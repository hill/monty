"""The Python half of monty's sqlite package.

Every name here answers a `native` declaration in sqlite.mt. That file is
the source of truth for types, so the checker never imports this one.

Rows leave as Json. That is deliberate: the driver's job ends at untyped
data, and the caller converts with monty's own door, `rows as Order[]`,
which applies constraints, defaults and `T?` for SQL NULL for free.
"""

import sqlite3

from monty.errors import MontyError
from monty.values import MISSING, JsonValue, Stream

# Above this, a float cannot represent every integer, so a SQLite INTEGER
# would arrive silently wrong. Monty has one numeric type, so the honest
# thing is to refuse rather than round.
SAFE_INTEGER = 2**53


class Db:
    """An open database. Opaque to monty: it has no fields and no methods,
    and every operation is a function in the package that takes it."""

    def __init__(self, path: str):
        self.path = path
        self.connection = sqlite3.connect(path)
        self.connection.row_factory = sqlite3.Row
        # How many transactions are open. A write inside one must not
        # commit, or the transaction it belongs to has nothing left to
        # roll back.
        self.depth = 0

    def settle(self):
        if self.depth == 0:
            self.connection.commit()

    def monty_repr(self) -> str:
        return f"<db {self.path}>"


def _value(column: str, value):
    """One SQLite value as a monty value."""
    if value is None:
        return MISSING
    if isinstance(value, bool):
        return value
    if isinstance(value, int):
        if abs(value) > SAFE_INTEGER:
            raise MontyError(
                f"{column} holds {value}, which monty cannot represent exactly",
                hint="monty has one numeric type; select the column as text",
            )
        return float(value)
    if isinstance(value, float):
        return value
    if isinstance(value, str):
        return value
    raise MontyError(
        f"{column} holds a {type(value).__name__}, which monty has no type for",
        hint="monty has no bytes type; select hex(column) instead",
    )


def _row(row) -> dict:
    # keys() is required: iterating a sqlite3.Row yields values, not names.
    return {key: _value(key, row[key]) for key in row.keys()}  # noqa: SIM118


def _params(params) -> dict:
    """Named parameters arrive as a monty record, which is a dict. Records
    are the only heterogeneous container monty has, and named binding is
    safer than positional anyway."""
    if not isinstance(params, dict):
        raise MontyError("parameters bind through a record, as in {id: 1}")
    out = {}
    for key, value in params.items():
        out[key] = None if value is MISSING else value
    return out


def _execute(db, sql: str, params):
    if not isinstance(db, Db):
        raise MontyError("this wants an open database")
    try:
        return db.connection.execute(sql, _params(params))
    except sqlite3.Error as error:
        raise MontyError(f"{error}", hint=sql.strip().splitlines()[0]) from error


def open(path):
    try:
        return Db(str(path))
    except sqlite3.Error as error:
        raise MontyError(f"cannot open {path}: {error}") from error


def close(db):
    db.connection.close()


def query(db, sql, params):
    return JsonValue([_row(row) for row in _execute(db, sql, params).fetchall()])


def rows(db, sql, params):
    cursor = _execute(db, sql, params)

    def rows():
        for row in cursor:
            yield JsonValue(_row(row))

    return Stream(f"rows of {sql.strip().splitlines()[0]}", rows())


def execute(db, sql, params):
    cursor = _execute(db, sql, params)
    db.settle()
    return float(max(cursor.rowcount, 0))


def script(db, sql):
    try:
        db.connection.executescript(sql)
    except sqlite3.Error as error:
        raise MontyError(f"{error}") from error
    db.settle()


def insert(db, table, row):
    if not isinstance(row, dict) or not row:
        raise MontyError("insert wants a record with at least one field")
    columns = ", ".join(f'"{name}"' for name in row)
    holes = ", ".join(f":{name}" for name in row)
    cursor = _execute(db, f'insert into "{table}" ({columns}) values ({holes})', row)
    db.settle()
    return float(cursor.lastrowid or 0)


def insert_all(db, table, rows):
    if not rows:
        return 0.0
    shape = list(rows[0])
    for row in rows:
        if list(row) != shape:
            raise MontyError("every row in insert_all must have the same fields")
    columns = ", ".join(f'"{name}"' for name in shape)
    holes = ", ".join(f":{name}" for name in shape)
    sql = f'insert into "{table}" ({columns}) values ({holes})'
    try:
        db.connection.executemany(sql, [_params(row) for row in rows])
    except sqlite3.Error as error:
        raise MontyError(f"{error}", hint=sql) from error
    db.settle()
    return float(len(rows))


def tables(db):
    rows = db.connection.execute(
        "select name from sqlite_master where type = 'table' order by name"
    ).fetchall()
    return [row["name"] for row in rows]


def columns(db, table):
    rows = _execute(db, f'pragma table_info("{table}")', {}).fetchall()
    if not rows:
        raise MontyError(f"no table named {table!r}")
    return JsonValue(
        [
            {
                "name": row["name"],
                "type": row["type"].lower(),
                "required": bool(row["notnull"]),
            }
            for row in rows
        ]
    )


def one(db, sql, params):
    row = _execute(db, sql, params).fetchone()
    return MISSING if row is None else JsonValue(_row(row))


def transaction(interpreter, line, db, body):
    """Run a monty closure inside a transaction, rolling back if it fails.

    This is the one operation that needs to call back into monty, and it
    is why native functions may take the interpreter: with no `try` in the
    language, a callback is the only place a rollback can live.
    """
    db.depth += 1
    try:
        interpreter.call(body, [], {}, line)
    except Exception:
        db.depth -= 1
        db.connection.rollback()
        raise
    db.depth -= 1
    db.settle()


transaction.wants_interpreter = True
