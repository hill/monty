---
title: Derives
summary: Files, databases, command lines and test data written from one type.
order: 7.5
---

`@derive` writes Monty from a declaration. It is checked like the code you write
yourself, and `monty expand file.mt` prints it.

## Reading a file of rows

`Csv` checks every row against the type on the way in.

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

`Gen` gives a distribution over the whole type, inside its constraints. A test
that loops over it runs 100 samples, and reports the smallest failure it finds.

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

`Row` keeps a record in SQLite.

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

`Args` reads one. A field with no default is an argument and a field with one
is a flag. `--help` comes from the doc comments.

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

`Http` gives a service a server, a client and an OpenAPI description. `Cli` gives
one a command for each operation.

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

`Batches.client(url)` is a layer, so a program that asks a server is the same
program that read them from memory.
