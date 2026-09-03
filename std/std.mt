# monty's standard library.
#
# The stream combinators: pulling a stream into a list, and filtering,
# mapping and cutting one lazily. A stream is single-use and endless, so
# none of these can be a method the way a list's can.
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
fn map_stream[T, U](source: Stream[T], change: fn(T) -> U) -> Stream[U] {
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

test "a collected stream reaches the list methods" {
  assert collect(counting(1).take(5)).filter(fn(n: num) => n % 2 == 0) == [2, 4]
  assert collect(counting(1).take(3)).reverse() == [3, 2, 1]
}
