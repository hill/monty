---
title: Streams
summary: Sequences made one element at a time.
order: 4.5
---

A `Stream[T]` gives its elements as they are asked for. It suits a file larger
than memory, and a sequence with no end.

```monty
fn halving(from: num) -> Stream[num] {
  let n = from
  while true {
    yield n
    n = n / 2
  }
}

print(halving(80).take(4).collect())
```

```text
[80, 40, 20, 10]
```

A function that says `yield` runs only as far as its reader goes, so the loop
above costs four turns.

## Working on one

`map`, `filter` and `take` give another stream. Nothing runs until something
reads it, with a `for`, `collect` or `reduce`.

```monty
fn readings() -> Stream[num] {
  for c in [12, 15, 11, 19, 14] {
    yield c
  }
}

for warm in readings().filter(fn(c: num) => c > 13).map(fn(c: num) => c * 1.8 + 32) {
  print(warm)
}
```

```text
59
66.2
57.2
```

A stream is read once. `collect` gives a list, which can be read again.

## Files

`read` holds the whole file. The record readers in
`csv` and `bio` are streams. Here is a mean over a file, in the memory one row
takes.

```monty
use "csv"

fn mean_of(path: str) -> num {
  let total = 0
  let n = 0
  for row in csv.typed_rows(path, {celsius: "num"}) {
    let r = row as {celsius: num}
    total = total + r.celsius
    n = n + 1
  }
  return total / n
}

provide MemFs({"log.csv": "celsius\n10\n14\n"}) {
  print(mean_of("log.csv"))
}
```

```text
12
```
