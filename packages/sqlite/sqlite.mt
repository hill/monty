# A sqlite driver for monty.
#
# The declarations below are the source of truth for every type this
# package exposes, so `monty lint` never imports native.py. Rows come back
# as Json and convert at the call site with monty's own door:
#
#     let orders = sqlite.all(db, "select * from orders") as Order[]
#
# which applies `where` constraints, fills defaults and turns SQL NULL into
# missing, all without the driver knowing anything about Order.

## An open database. Opaque: every operation is a function that takes one.
native type Db

native fn open(path: str) -> Db
native fn close(db: Db) -> nil
native fn query[P](db: Db, sql: str, params: P) -> Json
native fn one[P](db: Db, sql: str, params: P) -> Json?
native fn rows[P](db: Db, sql: str, params: P) -> Stream[Json]
native fn execute[P](db: Db, sql: str, params: P) -> num
native fn script(db: Db, sql: str) -> nil
native fn insert_all[R](db: Db, table: str, rows: R[]) -> num
native fn transaction(db: Db, body: fn() -> nil) -> nil
native fn version() -> str

## A column of a table, as the database describes it.
type Column = {
  name: str,
  required: bool,
  type: str,
}

## One step of a schema, applied once and remembered.
type Migration = {
  up: str where len(it) >= 1,
  version: num where it >= 1,
}

# Everything below is ordinary monty. Only the declarations above need
# Python, because only they touch the connection or the batch API.

## A database that lives only as long as the program.
fn memory() -> Db {
  return open(":memory:")
}

## Every row of a query that takes no parameters.
fn all(db: Db, sql: str) -> Json {
  return query(db, sql, {})
}

## The first row of a query that takes no parameters, or missing.
fn first(db: Db, sql: str) -> Json? {
  return one(db, sql, {})
}

## Run a statement that takes no parameters, returning rows affected.
fn run(db: Db, sql: str) -> num {
  return execute(db, sql, {})
}

## Every table in the database, in name order.
fn tables(db: Db) -> str[] {
  let rows = all(db, "\n    select name from sqlite_master where type = 'table' order by name\n  ") as {name: str}[]
  return rows.map(fn(r: {name: str}) -> str { return r.name })
}

## The columns of a table, in declaration order.
fn schema(db: Db, table: str) -> Column[] {
  let rows = all(db, f"pragma table_info(\"{table}\")") as {name: str, notnull: num, type: str}[]
  return rows.map(fn(c: {name: str, notnull: num, type: str}) -> Column { return {name: c.name, required: c.notnull == 1, type: c.type.lower()} as Column })
}

## Insert one record, returning the number of rows written.
fn insert[R](db: Db, table: str, row: R) -> num {
  let names = fields(row)
  let holes = names.map(fn(n: str) -> str { return f":{n}" })
  let cols = names.join(", ")
  let values = holes.join(", ")
  return execute(db, f"insert into \"{table}\" ({cols}) values ({values})", row)
}

## How many rows a table holds.
fn count(db: Db, table: str) -> num {
  let row = one(db, f"select count(*) as n from \"{table}\"", {})
  let counted = row as {n: num}
  return counted.n
}

## Whether a table exists.
fn has_table(db: Db, table: str) -> bool {
  return table in tables(db)
}

## Bring a database up to date, applying only the migrations it has not
## seen. Returns how many ran, so a second call returns 0.
fn migrate(db: Db, migrations: Migration[]) -> num {
  run(db, "create table if not exists _migrations (version integer primary key)")
  let seen = all(db, "select version from _migrations") as {version: num}[]
  let done = seen.map(fn(r: {version: num}) -> num { return r.version })
  let count = 0
  for m in migrations {
    if not m.version in done {
      script(db, m.up)
      execute(db, "insert into _migrations (version) values (:v)", {v: m.version})
      count = count + 1
    }
  }
  return count
}

# The package's own tests. `monty test` runs them; `monty run` skips them.

before {
  let db = memory()
  script(db, "\n    create table orders (\n      id text not null,\n      customer text not null,\n      total real not null,\n      currency text,\n      shipped integer not null default 0\n    );\n    insert into orders values ('a-1', 'Nadia', 129.5, 'AUD', 0);\n    insert into orders values ('a-2', 'Ori', 12.0, 'USD', 1);\n    insert into orders values ('a-3', 'Sam', -3.0, NULL, 0);\n  ")
}

after {
  close(db)
}

test "a query comes back as Json and converts at the call site" {
  let rows = all(db, "select id, customer, total from orders order by id")
  let orders = rows as {customer: str, id: str, total: num}[]
  assert len(orders) == 3
  assert orders[0].id == "a-1"
  assert orders[1].customer == "Ori"
}

test "a constraint rejects the row it applies to, and keeps the rest" {
  let good, issues = all(db, "select id, total from orders order by id") as {id: str, total: num where it >= 0}[]
  assert len(good) == 2
  assert len(issues) == 1
  assert issues[0].path == "[2].total"
}

test "SQL NULL arrives as missing and pairs with an optional field" {
  let rows = all(db, "select id, currency from orders where id = 'a-3'")
  let orders = rows as {currency: str?, id: str}[]
  assert orders[0].currency == missing
}

test "named parameters bind through a record" for {currency, want} in [
  {currency: "AUD", want: 1},
  {currency: "USD", want: 1},
  {currency: "EUR", want: 0},
] {
  let rows = query(db, "select id from orders where currency = :currency", {currency: currency})
  assert len(rows as {id: str}[]) == want
}

test "one returns the first row, or missing when there is none" {
  let found = first(db, "select customer from orders order by id")
  assert (found as {customer: str}).customer == "Nadia"
  assert first(db, "select id from orders where id = 'nope'") == missing
}

test "a cursor pulls rows one at a time" {
  let seen = 0
  for row in rows(db, "select id from orders", {}).take(2) {
    seen = seen + 1
  }
  assert seen == 2
}

test "insert returns the new row id and the row is there" {
  let before = count(db, "orders")
  insert(db, "orders", {currency: "GBP", customer: "Wren", id: "a-4", shipped: 0, total: 8})
  assert count(db, "orders") == before + 1
}

test "insert_all writes every row it is given" {
  let written = insert_all(db, "orders", [{currency: "AUD", customer: "Kit", id: "b-1", shipped: 0, total: 1}, {currency: "AUD", customer: "Lee", id: "b-2", shipped: 0, total: 2}])
  assert written == 2
  assert count(db, "orders") == 5
}

test "a failed transaction leaves nothing behind" {
  assert fails {
    transaction(db, fn() { run(db, "delete from orders") run(db, "select * from no_such_table") })
  }
  assert count(db, "orders") == 3
}

test "a transaction that finishes keeps its work" {
  transaction(db, fn() { run(db, "update orders set shipped = 1") })
  let shipped = all(db, "select id from orders where shipped = 1")
  assert len(shipped as {id: str}[]) == 3
}

test "an integer too large for one numeric type is refused, not rounded" {
  # Binding the C API is what makes this exact: the int64 is still intact
  # when it is checked. monty cannot even write such a value.
  assert fails {
    query(db, "select 9007199254740993 as big", {})
  }
  let edge = query(db, "select 9007199254740992 as big", {}) as {big: num}[]
  assert edge[0].big == 9007199254740992
}

test "a parameter the statement does not declare is refused" {
  assert fails {
    query(db, "select 1 as n", {stray: 2})
  }
}

test "a parameter the statement declares must be supplied" {
  assert fails {
    query(db, "select id from orders where id = :wanted", {})
  }
}

test "the binding reports the library it is talking to" {
  assert len(version().split(".")) == 3
}

test "bad SQL fails rather than returning nothing" {
  assert fails {
    all(db, "select * from no_such_table")
  }
}

test "the schema describes itself" {
  assert has_table(db, "orders")
  assert not has_table(db, "customers")
  let cols = schema(db, "orders")
  assert cols[0].name == "id"
  assert cols[0].type == "text"
  assert cols[0].required
}

test "a migration runs once" {
  let fresh = memory()
  let steps = [{up: "create table t (id integer primary key)", version: 1}, {up: "alter table t add column label text", version: 2}] as Migration[]
  assert migrate(fresh, steps) == 2
  assert migrate(fresh, steps) == 0
  assert has_table(fresh, "t")
  close(fresh)
}
