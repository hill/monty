# Tables as text, one row at a time.
#
# A file of text holds no types, so a column says how it reads and `as`
# checks the row it lands in. `@derive(Csv)` writes both from a type.
#
#     use "csv"
#     csv.typed("orders.csv", {total: "num"}) as Order[]
#     csv.write("orders.csv", orders)
#
# The rules are RFC 4180's. Quotes hold separators, line breaks and other
# quotes, and a `.tsv` file is separated by tabs without being told.

native type _Reader

## A file being written a row at a time, from [writer].
native type Writer

native fn _open[K](path: str, kinds: K, separator: str, header: bool) -> _Reader needs { Fs }

native fn _next(reader: _Reader) -> Json?

native fn _all[K](path: str, kinds: K, separator: str, header: bool) -> Json needs { Fs }

## Every row of a file as text. A file without a header gives lists in
## place of records.
fn read(path: str, separator: str = "", header: bool = true) -> Json {
  return _all(path, {}, separator, header)
}

## Every row of a file, with the columns in [kinds] read as str, num, bool,
## dur or json. A `?` after the kind makes an empty cell missing. A cell that
## does not read as its kind stays text, so `as` reports it with its row.
##
##     csv.typed("orders.csv", {paid: "bool", total: "num?"}) as Order[]
fn typed[K](path: str, kinds: K, separator: str = "") -> Json {
  return _all(path, kinds, separator, true)
}

fn _pull(reader: _Reader) -> Stream[Json] {
  while true {
    let row = _next(reader)
    if row == missing {
      break
    } else {
      yield row
    }
  }
}

## The rows of a file as they are read, so a file larger than memory is only
## a longer loop.
fn rows(path: str, separator: str = "", header: bool = true) -> Stream[Json] {
  return _pull(_open(path, {}, separator, header))
}

## The rows of a file as they are read, with [kinds] as in [typed].
fn typed_rows[K](path: str, kinds: K, separator: str = "") -> Stream[Json] {
  return _pull(_open(path, kinds, separator, true))
}

## Every row in a piece of text.
native fn parse(text: str, separator: str = ",", header: bool = true) -> Json

## Records as text, with their field names for a header. A missing value is
## an empty cell, and a list or a record is written as JSON.
native fn format[R](rows: R[], separator: str = ",") -> str

## Write records to a file, replacing it, and return how many there were.
native fn write[R](path: str, rows: R[], separator: str = "") -> num needs { Fs }

## Open a file to write one row at a time with [add]. Nothing is certain to
## be on disk until [finish].
native fn writer(path: str, separator: str = "") -> Writer needs { Fs }

## Write one record. The first one names the columns.
native fn add[R](writer: Writer, row: R) -> nil

## Close the file, returning how many rows went into it.
native fn finish(writer: Writer) -> num needs { Fs }

test "text becomes rows and rows become text" {
  let found = parse("name,total\nAda,\"1,200\"\n") as {name: str, total: str}[]
  assert found == [{name: "Ada", total: "1,200"}]
  assert format(found) == "name,total\r\nAda,\"1,200\"\r\n"
}

test "a file round trips through its types" {
  let path = "/tmp/monty-csv-test.csv"
  let paid = [{name: "Ada", total: 12.5}, {name: "O\"Neil", total: 3}]
  assert write(path, paid) == 2
  assert typed(path, {total: "num"}) as {name: str, total: num}[] == paid
}

test "rows arrive one at a time" {
  let path = "/tmp/monty-csv-test.tsv"
  let out = writer(path)
  for n in range(5) {
    out.add({n: n})
  }
  assert out.finish() == 5
  let first = typed_rows(path, {n: "num"}).take(2).map(fn(r: Json) => (r as {n: num}).n).collect()
  assert first == [0, 1]
}

test "a bad cell is an issue with its row" {
  let path = "/tmp/monty-csv-test.csv"
  write(path, [{total: "12"}, {total: "twelve"}])
  let good, issues = typed(path, {total: "num"}) as {total: num}[]
  assert len(good) == 1
  assert issues[0].path == "[1].total"
}

test "a ragged file is refused" {
  assert fails {
    parse("a,b\n1\n")
  }
}

test "a file can live in memory" {
  provide MemFs(Map()) {
    assert write("a.csv", [{name: "Ada", note: "two\r\nlines"}]) == 1
    assert Fs.read("a.csv") == "name,note\r\nAda,\"two\r\nlines\"\r\n"
    assert read("a.csv") as {name: str, note: str}[] == [{name: "Ada", note: "two\r\nlines"}]
    assert len(rows("a.csv").collect()) == 1
  }
}

test "a file written row by row can live in memory" {
  let held: Map[str, str] = Map()
  provide MemFs(held) {
    let out = writer("a.csv")
    out.add({n: 1})
    out.add({n: 2})
    assert out.finish() == 2
  }
  assert held["a.csv"] == "n\r\n1\r\n2\r\n"
}

test "a file begun in memory does not end up on the disk" {
  let held: Writer[] = []
  provide MemFs(Map()) {
    held.push(writer("/tmp/monty-csv-stray.csv"))
  }
  assert fails {
    held[0].finish()
  }
  assert not Fs.exists("/tmp/monty-csv-stray.csv")
}
