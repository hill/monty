---
title: Derives
summary: Files, databases, command lines and test data written from one type.
order: 7.5
---

The `@derive` attribute generates Monty code from a type or service
declaration. That saves you from writing repetitive parsing, validation,
storage, and API boilerplate by hand. Monty type-checks generated code just
like handwritten code, and you can inspect the exact output by running
`monty expand file.mt`.

## Reading a file of rows

`@derive(Csv)` generates a typed CSV reader that validates every row against
your record's field types and `where` constraints as it loads the file.

```monty
@derive(Csv)
type Reading = {
  station: str,
  celsius: num where it > -90 and it < 60,
}

provide MemFs({"log.csv": "station,celsius\nnorth,11.5\nsouth,8\n"}) {
  let log = Reading.read_csv("log.csv")
  print(log.map(fn(r: Reading) -> num => r.celsius).sum() / len(log))
}
```

```text
9.75
```

## Making values up

`@derive(Gen)` generates a distribution of random test values that satisfy the
type's constraints. A property test using `for s in Sample.gen()` runs 100
generated samples and shrinks any failure down to the smallest counterexample
that it can find.

```monty
@derive(Gen)
type Sample = {
  mass: num where it >= 1,
  volume: num where it >= 1,
}

fn density(s: Sample) -> num => s.mass / s.volume

test "twice as much of a thing is as dense" for s in Sample.gen() {
  let double = {mass: s.mass * 2, volume: s.volume * 2} as Sample
  assert density(double) near density(s)
}
```

## Keeping rows

`@derive(Row)` generates table creation, insert, and query helpers for storing
records in SQLite.

```monty
use "sqlite"

@derive(Row)
type Batch = {
  id: num?,
  sample: str,
  milligrams: num where it >= 0,
}

let db = sqlite.memory()
Batch.create(db)
Batch.insert(db, {id: missing, sample: "A", milligrams: 12})
Batch.insert(db, {id: missing, sample: "B", milligrams: 31})
print(Batch.where(db, "milligrams > :least", {least: 20}))
```

```text
[{id: 2, sample: "B", milligrams: 31}]
```

## A command line

`@derive(Args)` generates a command-line parser from a record type. Fields
without default values become positional arguments, and fields with defaults
become named flags. Monty also generates `--help` output from your doc
comments.

```monty
## Show the first rows of a file.
##
## path: the file to read
## top: how many rows to show
@derive(Args)
type Options = {
  path: str,
  top: num where it >= 1 = 10,
}

print(Options.parse(["runs.csv", "--top", "3"]))
```

```text
{path: "runs.csv", top: 3}
```

## A service over HTTP

`@derive(Http)` generates an HTTP server, a typed client layer, and an OpenAPI
schema directly from a `service` declaration. `@derive(Cli)` generates a
command-line subcommand for each operation in the service.

```monty
@derive(Http)
service Batches {
  @get("/batches/{id}")
  fn get(id: num) -> {id: num, sample: str}
}

layer Held: Batches {
  fn get(id: num) -> {id: num, sample: str} => {id: id, sample: "A"}
}

fn serve_them() {
  provide Held {
    Batches.serve(8080)
  }
}

print(fields(Batches.openapi() as {openapi: Json, paths: Json}))
```

```text
["openapi", "paths"]
```

Because `Batches.client(url)` returns a normal service layer, the same code
can either call a remote HTTP server or run against an in-memory layer
without changing a single line of business logic.
