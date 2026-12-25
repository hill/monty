# Derives

`@derive` writes code from a declaration. `monty expand file.mt` prints what it wrote.

`Row` keeps a record in SQLite and `Gen` makes values up.

```monty
use "sqlite"

@derive(Row, Gen)
type Book = {
  id: num?,
  title: str where len(it) >= 1,
  price: num where it >= 0,
}

test "a row" {
  let db = sqlite.memory()
  Book.create(db)
  let kept = Book.insert(db, {id: missing, title: "Emma", price: 8})
  assert kept.id == 1
  assert Book.where(db, "price < :most", {most: 10}) == [kept]
}

test "any book has a title" for book in Book.gen() {
  assert len(book.title) >= 1
}
```

`Csv` reads and writes a file with a header.

```monty
@derive(Csv)
type Sale = {
  sku: str,
  total: num,
}

test "a file" {
  provide MemFs({"sales.csv": "sku,total\nA,3\nB,4\n"}) {
    let sales = Sale.read_csv("sales.csv")
    assert sales.map(fn(s: Sale) => s.total).sum() == 7
  }
}
```

`Args` reads a command line. A field with no default is an argument, a field with one is a flag.

```monty
@derive(Args)
type Options = {
  path: str,
  top: num where it >= 1 = 10,
  loud: bool = false,
}

test "a command line" {
  assert Options.parse(["a.txt", "--top", "3"]) == {path: "a.txt", top: 3, loud: false}
}
```

`Http` and `Cli` go on a service. `Http` gives it `handle`, `serve`, `client` and `openapi`. `Cli` gives it a command for each operation.

```monty
@derive(Cli)
service Greeter default Polite {
  ## Say hello.
  ## name: who to greet
  fn hello(name: str) -> str
}

layer Polite: Greeter {
  fn hello(name: str) -> str => "Good day, ${name}."
}

test "an unknown command is refused" {
  assert fails {
    Greeter.cli(["goodbye", "Ada"])
  }
}
```
