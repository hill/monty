# monty's standard library.
#
# Everything a program keeps rewriting: pulling a stream into a list,
# filtering and mapping lazily, and the small list and string helpers that
# are not primitive enough to be builtins.
#
# It is an ordinary monty package, found on the search path like any
# other, and it is written in monty so it reads as an example of the
# language rather than a black box:
#
#     use "std"
#     std.collect(std.take_while(source, small))

# ---- streams -------------------------------------------------------

## Pull a stream into a list, which is where laziness ends.
##
##   collect(counting(1).take(3))  #=> [1, 2, 3]
fn collect[T](source: Stream[T]) -> T[] {
  let out = []
  for value in source {
    out = out + [value]
  }
  return out
}

## Keep only the elements a test accepts, lazily.
fn keep[T](source: Stream[T], wanted: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if wanted(value) {
      yield value
    }
  }
}

## Apply a function to every element, lazily.
fn map_stream[T](source: Stream[T], change: fn(T) -> T) -> Stream[T] {
  for value in source {
    yield change(value)
  }
}

## Everything up to the first element a test rejects.
fn take_while[T](source: Stream[T], wanted: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if not wanted(value) {
      break
    }
    yield value
  }
}

## Everything after the first element a test rejects.
fn drop_while[T](source: Stream[T], unwanted: fn(T) -> bool) -> Stream[T] {
  let dropping = true
  for value in source {
    if dropping and not unwanted(value) {
      dropping = false
    }
    if not dropping {
      yield value
    }
  }
}

## The numbers from `from` up, without end.
fn counting(from: num) -> Stream[num] {
  let n = from
  while true {
    yield n
    n = n + 1
  }
}

## Each element paired with its position, starting at zero.
fn enumerate[T](source: Stream[T]) -> Stream[{at: num, value: T}] {
  let i = 0
  for value in source {
    yield {at: i, value: value}
    i = i + 1
  }
}

# ---- lists ---------------------------------------------------------

## The first element, or missing when there is none.
fn first[T](items: T[]) -> T? {
  if len(items) == 0 {
    return missing
  }
  return items[0]
}

## The last element, or missing when there is none.
fn last[T](items: T[]) -> T? {
  if len(items) == 0 {
    return missing
  }
  return items[len(items) - 1]
}

## Whether any element passes a test.
fn any[T](items: T[], wanted: fn(T) -> bool) -> bool {
  for item in items {
    if wanted(item) {
      return true
    }
  }
  return false
}

## Whether every element passes a test.
fn all_of[T](items: T[], wanted: fn(T) -> bool) -> bool {
  for item in items {
    if not wanted(item) {
      return false
    }
  }
  return true
}

## The elements in reverse.
fn reverse[T](items: T[]) -> T[] {
  let out = []
  let i = len(items) - 1
  while i >= 0 {
    out = out + [items[i]]
    i = i - 1
  }
  return out
}

## The list without duplicates, keeping the first of each.
fn unique[T](items: T[]) -> T[] {
  let out = []
  for item in items {
    if not item in out {
      out = out + [item]
    }
  }
  return out
}

## The list in fixed-size chunks, the last possibly short.
fn chunks[T](items: T[], size: num where it >= 1) -> T[][] {
  let out = []
  let i = 0
  while i < len(items) {
    out = out + [items[i:i + size]]
    i = i + size
  }
  return out
}

# ---- tests ---------------------------------------------------------

test "collect ends the laziness" {
  assert collect(counting(1).take(3)) == [1, 2, 3]
}

test "keep and map_stream compose over an endless source" {
  let evens = keep(counting(1), fn(n: num) -> bool { return n % 2 == 0 })
  let squares = map_stream(evens, fn(n: num) -> num { return n * n })
  assert collect(squares.take(3)) == [4, 16, 36]
}

test "take_while stops at the first rejection" {
  assert collect(take_while(counting(1), fn(n: num) -> bool { return n < 4 })) == [1, 2, 3]
}

test "drop_while skips the leading run" {
  assert collect(drop_while(counting(1), fn(n: num) -> bool { return n < 4 }).take(2)) == [4, 5]
}

test "enumerate counts from zero" {
  let pairs = collect(enumerate(counting(10)).take(2))
  assert pairs[0].at == 0
  assert pairs[0].value == 10
  assert pairs[1].at == 1
}

test "first and last handle the empty list" {
  assert first([1, 2]) == 1
  assert last([1, 2]) == 2
  let none = []
  assert first(none) == missing
  assert last(none) == missing
}

test "any and all_of" for {items, some, every} in [
  {items: [1, 2, 3], some: true, every: false},
  {items: [2, 4], some: true, every: true},
  {items: [1, 3], some: false, every: false},
] {
  let even = fn(n: num) -> bool { return n % 2 == 0 }
  assert any(items, even) == some
  assert all_of(items, even) == every
}

test "reverse and unique" {
  assert reverse([1, 2, 3]) == [3, 2, 1]
  assert reverse([]) == []
  assert unique([1, 2, 1, 3, 2]) == [1, 2, 3]
}

test "chunks keeps a short tail" for {items, size, want} in [
  {items: [1, 2, 3, 4], size: 2, want: 2},
  {items: [1, 2, 3], size: 2, want: 2},
  {items: [], size: 3, want: 0},
] {
  assert len(chunks(items, size)) == want
}
