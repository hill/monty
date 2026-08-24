# Lazy sequences: generators, cursors and the things that never end.
# Run: just run examples/streams.mt

# A function that yields returns a Stream. Nothing in it runs until
# something pulls, and it stops the moment the puller stops asking.
fn counting(from: num) -> Stream[num] {
  let n = from
  while true {
    yield n
    n = n + 1
  }
}

# An unbounded stream is an ordinary value. take(n) bounds it.
for n in counting(1).take(5) {
  print(n)
}

## Pull a stream into a list, which is where laziness ends.
fn collect[T](source: Stream[T]) -> T[] {
  let out = []
  for value in source {
    out = out + [value]
  }
  return out
}

## Keep only the elements a test accepts.
fn only[T](source: Stream[T], keep: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if keep(value) {
      yield value
    }
  }
}

## Apply a function to every element, lazily.
fn through[T](source: Stream[T], change: fn(T) -> T) -> Stream[T] {
  for value in source {
    yield change(value)
  }
}

# Generators compose, and the whole pipeline stays lazy: the source is
# infinite, and only six values are ever produced.
let squares_of_evens = through(only(counting(1), fn(n: num) -> bool { return n % 2 == 0 }), fn(n: num) -> num { return n * n })
for n in squares_of_evens.take(6) {
  print("square of an even:", n)
}

## Everything up to the first element a test rejects. `break` is what
## makes this expressible over an endless source: without it the loop
## would keep pulling forever after the last value it wanted.
fn until[T](source: Stream[T], stop: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if stop(value) {
      break
    }
    yield value
  }
}

let small = until(counting(10), fn(n: num) -> bool { return n > 13 })
print("counted while small:", collect(small))

test "a stream is lazy: an infinite source is fine if you stop pulling" {
  assert collect(counting(1).take(3)) == [1, 2, 3]
}

test "take bounds a stream" for {n, want} in [
  {n: 0, want: 0},
  {n: 1, want: 1},
  {n: 4, want: 4},
] {
  assert len(collect(counting(1).take(n))) == want
}

test "generators compose without materialising anything" {
  let evens = only(counting(1), fn(n: num) -> bool { return n % 2 == 0 })
  assert collect(evens.take(4)) == [2, 4, 6, 8]
}

test "a stream is single use" {
  let once = counting(1).take(2)
  assert collect(once) == [1, 2]
  # It is drained now, so a second pull sees nothing.
  assert collect(once) == []
}

test "a generator over a finite list ends on its own" {
  fn firsts(words: str[]) -> Stream[str] {
    for w in words {
      if len(w) > 0 {
        yield w[0]
      }
    }
  }
  assert collect(firsts(["alpha", "", "beta"])) == ["a", "b"]
}

test "while loops until the condition goes false" {
  let n = 1
  let doubled = 0
  while n < 100 {
    n = n * 2
    doubled = doubled + 1
  }
  assert n == 128
  assert doubled == 7
}

test "break leaves a loop over an endless source" {
  assert collect(until(counting(1), fn(n: num) -> bool { return n > 3 })) == [1, 2, 3]
}

test "break leaves the nearest loop only" {
  let seen = 0
  for a in [1, 2] {
    for b in [1, 2, 3] {
      if b == 2 {
        break
      }
      seen = seen + 1
    }
  }
  assert seen == 2
}

test "a stream of files is a stream of names" {
  # watch() and tail() never end; files() is the eager counterpart, and
  # both hand back the same thing.
  assert len(files("examples/*.mt")) > 0
}
