# SQLite, with rows that arrive as Json and convert at the call site.
#
#     use "sqlite"
#     let db = sqlite.open("shop.db")
#     let orders = db.all("select * from orders") as Order[]
#     db.query("select * from orders where total > :min", {min: 100}) as Order[]
#
# A value only ever reaches a statement as a bound parameter, by the name of
# a field. Interpolating one into the SQL is the mistake this shape exists to
# prevent. `@derive(Row)` writes the statements for a type.

## An open database.
native type Db

native type _Cursor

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

## The version of SQLite in this binary.
native fn version() -> str

## Open a database file, creating it if it is not there. Foreign keys are
## enforced, and a write waits five seconds for another program's to finish.
native fn open(path: str) -> Db needs { Fs }

## A database that lives only as long as the program. It cannot attach a
## file, so it reaches nothing outside.
native fn memory() -> Db

## Close a database. Using it afterwards is an error.
native fn close(db: Db) -> nil

## Every row of a query, with `:name` parameters bound from the fields of a
## record. A column declared `boolean` comes back as a bool and one declared
## `json` as the value inside it.
native fn query[P](db: Db, sql: str, params: P) -> Json

## The first row of a query, or missing when there is none.
native fn one[P](db: Db, sql: str, params: P) -> Json?

## Run a statement, returning how many rows it changed.
native fn execute[P](db: Db, sql: str, params: P) -> num

## Run every statement in a block of SQL.
native fn script(db: Db, sql: str) -> nil

native fn _cursor[P](db: Db, sql: str, params: P) -> _Cursor

native fn _next(cursor: _Cursor) -> Json?

## The rows of a query as they are read, so a large table is never held whole.
fn rows[P](db: Db, sql: str, params: P) -> Stream[Json] {
  let cursor = _cursor(db, sql, params)
  while true {
    let row = _next(cursor)
    if row == missing {
      break
    } else {
      yield row
    }
  }
}

## Every row of a query that takes no parameters.
fn all(db: Db, sql: str) -> Json {
  return query(db, sql, {})
}

## The first row of a query that takes no parameters, or missing.
fn first(db: Db, sql: str) -> Json? {
  return one(db, sql, {})
}

## Run a statement that takes no parameters.
fn run(db: Db, sql: str) -> num {
  return execute(db, sql, {})
}

## Insert one record, returning how many rows were written. A list or a
## record inside it is stored as JSON.
native fn insert[R](db: Db, table: str, row: R) -> num

## Insert many records. Either all of them land or none do.
native fn insert_all[R](db: Db, table: str, batch: R[]) -> num

## How many rows a table holds.
native fn count(db: Db, table: str) -> num

## Every table in the database, in name order.
fn tables(db: Db) -> str[] {
  let found = all(db, "select name from sqlite_master where type = 'table' order by name")
  return (found as {name: str}[]).map(fn(r: {name: str}) => r.name)
}

native fn _schema(db: Db, table: str) -> Json

## The columns of a table, in declaration order.
fn schema(db: Db, table: str) -> Column[] {
  return _schema(db, table) as Column[]
}

## Whether a table exists.
fn has_table(db: Db, table: str) -> bool {
  return table in tables(db)
}

## Run a body so that all of its work lands or none of it does, and give back
## what it returns. When the body fails its work is undone and the failure
## carries on. One inside another undoes only its own part.
##
##     db.transaction(fn() => transfer(from, to))
native fn transaction[T](db: Db, body: fn() -> T) -> T

## Bring a database up to date, applying in order only what it has not seen,
## and return how many steps that was. A step that fails leaves no trace.
native fn migrate(db: Db, migrations: Migration[]) -> num

# ---- tests ---------------------------------------------------------

before {
  let db = memory()
  script(db, "\n    create table orders (\n      id text not null,\n      customer text not null,\n      total real not null,\n      currency text,\n      shipped integer not null default 0\n    );\n    insert into orders values ('a-1', 'Nadia', 129.5, 'AUD', 0);\n    insert into orders values ('a-2', 'Ori', 12.0, 'USD', 1);\n    insert into orders values ('a-3', 'Sam', -3.0, null, 0);\n  ")
}

after {
  close(db)
}

test "it is bound to a real libsqlite3" {
  assert len(version().split(".")) == 3
}

test "a query comes back as Json and converts at the call site" {
  let orders = all(db, "select id, customer, total from orders order by id") as {customer: str, id: str, total: num}[]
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
  let orders = all(db, "select id, currency from orders where id = 'a-3'") as {currency: str?, id: str}[]
  assert orders[0].currency == missing
}

test "named parameters bind through a record" for {currency, want} in [
  {currency: "AUD", want: 1},
  {currency: "USD", want: 1},
  {currency: "EUR", want: 0},
] {
  let found = query(db, "select id from orders where currency = :currency", {currency: currency})
  assert len(found as {id: str}[]) == want
}

test "a bool parameter binds as the 0 or 1 the column holds" {
  let shipped = query(db, "select id from orders where shipped = :shipped", {shipped: true})
  assert (shipped as {id: str}[]).map(fn(r: {id: str}) => r.id) == ["a-2"]
  assert len(query(db, "select id from orders where shipped = :shipped", {shipped: false}) as {id: str}[]) == 2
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

test "insert writes a row and reports it" {
  let before = count(db, "orders")
  assert insert(db, "orders", {currency: "GBP", customer: "Wren", id: "a-4", shipped: 0, total: 8}) == 1
  assert count(db, "orders") == before + 1
}

test "insert_all writes every row it is given" {
  assert insert_all(db, "orders", [
    {currency: "AUD", customer: "Kit", id: "b-1", shipped: 0, total: 1},
    {currency: "AUD", customer: "Lee", id: "b-2", shipped: 0, total: 2},
  ]) == 2
  assert count(db, "orders") == 5
}

test "a transaction that finishes keeps its work" {
  transaction(db, fn() { run(db, "update orders set shipped = 1") })
  assert len(all(db, "select id from orders where shipped = 1") as {id: str}[]) == 3
}

test "a transaction that fails leaves nothing behind" {
  assert fails {
    transaction(db, fn() { run(db, "delete from orders") fail("changed my mind") })
  }
  assert count(db, "orders") == 3
}

test "a boolean column and a json column come back as themselves" {
  script(db, "create table flags (ready boolean, tags json)")
  insert(db, "flags", {ready: true, tags: ["a", "b"]})
  let found = first(db, "select * from flags") as {ready: bool, tags: str[]}
  assert found == {ready: true, tags: ["a", "b"]}
}

test "a hostile value is only a value" {
  let name = "x'; drop table orders; --"
  assert len(query(db, "select id from orders where id = :id", {id: name}) as Json[]) == 0
  assert count(db, "orders") == 3
}

test "bad SQL fails rather than returning nothing" {
  assert fails {
    all(db, "select * from no_such_table")
  }
}

test "an integer too large for one numeric type is refused, not rounded" {
  assert fails {
    all(db, "select 9007199254740993 as big")
  }
  let edge = all(db, "select 9007199254740992 as big") as {big: num}[]
  assert edge[0].big == 9007199254740992
}

test "a blob is refused, because monty has no bytes type" {
  assert fails {
    all(db, "select x'00ff' as v")
  }
  let hexed = all(db, "select hex(x'00ff') as v") as {v: str}[]
  assert hexed[0].v == "00FF"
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
  let steps = [
    {up: "create table t (id integer primary key)", version: 1},
    {up: "alter table t add column label text", version: 2},
  ] as Migration[]
  assert migrate(fresh, steps) == 2
  assert migrate(fresh, steps) == 0
  assert has_table(fresh, "t")
  close(fresh)
}

test "a closed database is refused rather than crashing" {
  let temp = memory()
  close(temp)
  assert fails {
    all(temp, "select 1")
  }
}

test "a file is refused when something else answers for the disk" {
  provide MemFs(Map()) {
    assert fails {
      open("/tmp/monty-sqlite-test-refused.db")
    }
    assert memory().tables() == []
  }
}
