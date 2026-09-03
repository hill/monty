# Generators, laziness, and the stream methods.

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
print(counting(10).take(3).collect())
print(counting(1).take(0).collect())

fn firsts(words: str[]) -> Stream[str] {
  for w in words {
    if len(w) > 0 {
      yield w[0]
    }
  }
}
print(firsts(["alpha", "", "beta", "c"]).collect())
print(firsts([]).collect())

let evens = counting(1).filter(fn(n: num) -> bool { return n % 2 == 0 })
print(evens.take(5).collect())

let squares = counting(1).map(fn(n: num) => n * n)
print(squares.take(5).collect())

fn until[T](source: Stream[T], stop: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if stop(value) {
      break
    }
    yield value
  }
}
print(until(counting(10), fn(n: num) => n > 13).collect())

let once = counting(1).take(2)
print(once.collect())
print(once.collect())

fn pull_two(source: Stream[num]) -> num[] {
  let out = []
  let taken = 0
  for v in source {
    out.push(v)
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
print(empty().collect())

print(counting(1).take_while(fn(n: num) => n < 4).collect())
print(counting(1).drop_while(fn(n: num) => n < 4).take(3).collect())
print(counting(7).enumerate().take(3).collect())

let words = counting(1).map(fn(n: num) => n * 2).take(4).collect()
print(words)
print(counting(1).filter(fn(n: num) => n % 3 == 0).take(2).collect())
