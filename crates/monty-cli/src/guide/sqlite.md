# SQLite

`open` takes a path and `memory` keeps the database in the process. Values go in as a record and never into the text of the query.

```monty
use "sqlite"

type Track = {
  title: str,
  plays: num,
}

fn library() -> sqlite.Db {
  let db = sqlite.memory()
  sqlite.script(db, "create table tracks (title text not null, plays integer not null)")
  sqlite.insert_all(db, "tracks", [{title: "Blue", plays: 12}, {title: "Hejira", plays: 30}])
  return db
}

test "a query is Json until it has a type" {
  let found = sqlite.query(library(), "select * from tracks where plays > :least", {least: 20}) as Track[]
  assert found == [{title: "Hejira", plays: 30}]
}
```

`one` gives a row or `missing`. `rows` is a stream, for a result too big to hold.

```monty
test "one row" {
  let db = library()
  assert sqlite.one(db, "select * from tracks where title = :title", {title: "Nope"}) == missing
  assert sqlite.count(db, "tracks") == 2
}
```

A transaction is undone when its block fails.

```monty
test "all or nothing" {
  let db = library()
  fn clear() -> nil {
    sqlite.execute(db, "update tracks set plays = :n", {n: 0})
    fail("stop")
  }
  assert fails {
    sqlite.transaction(db, clear)
  }
  assert sqlite.one(db, "select sum(plays) as total from tracks", {}) as {total: num} == {total: 42}
}
```

`migrate` applies the versions a database does not have yet.

```monty
test "migrations run once" {
  let db = sqlite.memory()
  let steps = [
    {version: 1, up: "create table albums (title text)"},
    {version: 2, up: "alter table albums add column year integer"},
  ] as sqlite.Migration[]
  sqlite.migrate(db, steps)
  sqlite.migrate(db, steps)
  assert sqlite.schema(db, "albums").map(fn(c: sqlite.Column) => c.name) == ["title", "year"]
}
```

For a table that matches a type, put `@derive(Row)` on the type. See `monty guide derives`.
