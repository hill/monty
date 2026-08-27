# Generators, laziness, and the combinators in std.

use "std"

fn counting(from: num) -> Stream[num] {
  let n = from
  while true {
    yield n
    n = n + 1
  }
}

for n in counting(1).take(4) {
  print(n)
}
print(std.collect(counting(10).take(3)))
print(std.collect(counting(1).take(0)))

fn firsts(words: str[]) -> Stream[str] {
  for w in words {
    if len(w) > 0 {
      yield w[0]
    }
  }
}
print(std.collect(firsts(["alpha", "", "beta", "c"])))
print(std.collect(firsts([])))

let evens = std.keep(counting(1), fn(n: num) -> bool { return n % 2 == 0 })
print(std.collect(evens.take(5)))

let squares = std.map_stream(counting(1), fn(n: num) => n * n)
print(std.collect(squares.take(5)))

fn until[T](source: Stream[T], stop: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if stop(value) {
      break
    }
    yield value
  }
}
print(std.collect(until(counting(10), fn(n: num) => n > 13)))

let once = counting(1).take(2)
print(std.collect(once))
print(std.collect(once))

fn pull_two(source: Stream[num]) -> num[] {
  let out = []
  let taken = 0
  for v in source {
    out = out + [v]
    taken = taken + 1
    if taken == 2 {
      break
    }
  }
  return out
}
let shared = counting(100)
print(pull_two(shared))
print(pull_two(shared))

fn empty() -> Stream[num] {
  for x in [] {
    yield x
  }
}
print(std.collect(empty()))

print(std.collect(std.take_while(counting(1), fn(n: num) => n < 4)))
print(std.collect(std.drop_while(counting(1), fn(n: num) => n < 4).take(3)))
print(std.collect(std.counting(5).take(3)))
print(std.collect(std.enumerate(counting(7)).take(3)))

let words = ["a", "bb", "ccc", "bb"]
print(std.first(words), std.last(words))
print(std.first([]), std.last([]))
print(std.any(words, fn(w: str) => len(w) == 3))
print(std.any(words, fn(w: str) => len(w) == 9))
print(std.all_of(words, fn(w: str) => len(w) >= 1))
print(std.all_of(words, fn(w: str) => len(w) >= 2))
print(std.reverse(words), std.reverse([]))
print(std.unique(words))
print(std.chunks([1, 2, 3, 4, 5], 2), std.chunks([1], 3))
