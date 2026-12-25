# Tables

> Design note. Implemented.

A `Table[T]` is a struct of arrays. A list of records keeps one record per
row, and a table keeps one buffer per field. The type is written once, as
an ordinary record, and the layout follows from it.

```monty
type Body = {x: num, v: num}
let bodies: Table[Body] = Table([{x: 0, v: 1}, {x: 10, v: -2}])
bodies.x = bodies.x + bodies.v * 0.1
```

## Rules

1. `t.x` is a `Column`, `t[i]` is a row. `for`, `len` and `push` work as
   they do on a list.
2. A column is its own type, because `+` joins two lists and has to add two
   columns. One function cannot do both without a reader guessing which.
3. An operator on a column works a value at a time and pairs a lone value
   with every one. Two columns of different lengths stop the program.
4. A comparison gives a `Column[bool]`. It picks rows, as a column of row
   numbers does, and it cannot be a
   condition without `all()` or `any()`. In `and` and `or` a column goes on
   the left, because a lone bool there can settle the answer by itself.
5. A write through the table lands. `t[i].x = v`, `t.x[i] = v`,
   `t[i]["x"] = v`, `t[i] = row` and `t.x = column` all do.
6. A column never changes. One read before a write keeps its values, and
   the buffer is copied at that write and not at the read.
7. A row is a copy. In `for r in t`, writing `r.x` is a check error,
   because the write would be lost without a word.
8. Every column has the same length. The constructor, `with` and
   assignment check it.
9. `mean` of an empty column is an error, and `min` of one is `missing`,
   as it is on a list. `sd` divides by n - 1.
10. A column over 12 values prints its first 6 and a count. `rows()` and
    `list()` print in full.

## Storage

A column of numbers is packed doubles. A column holding `missing`, text,
bools or anything else is a plain list, and a packed column becomes one
when its first `missing` arrives.

## Not covered

- One number type, so a `float32` or `uint8` buffer is widened to doubles.
- One dimension. A 7-joint action is seven columns or a list per row, and
  there is no tensor type.
- Parquet is read through the `robot` package and its pyarrow extra, and
  every value passes through Python on the way in.

`tests/tables.mt` states these rules as tests in monty.
