# The pipe, |>. A suffix at dot precedence, so x |> f(a) is f(x, a).

use "sys"

fn counting(from: num) -> Stream[num] {
  let n = from
  while true {
    yield n
    n = n + 1
  }
}

fn double(n: num) -> num {
  return n * 2
}

fn between(n: num, low: num, high: num) -> bool {
  return n >= low and n <= high
}

fn smallest(xs: num[]) -> num? {
  return xs.min()
}

fn shout(text: str, times: num) -> str {
  return (text.upper() + "! ").repeat(times).trim()
}

# Brackets are the author's choice, and the formatter leaves them as
# written, so both of these are double(3).
print(3 |> double)
print(3 |> double())
print(3 |> double |> double |> double)
print(7 |> between(1, 10))
print("hey" |> shout(2))

# The suffix binds tighter than every binary operator, so each of these
# groups exactly as the same line written with a dot would.
print(1 + 3 |> double())
print(3 |> double() * 11)
print([] |> smallest() ?? 0)

# A dotted target reaches a module function, and a pipe and a dot mix
# freely because they are the same kind of suffix.
print("monty" |> sys.sha1)
print("monty" |> sys.sha1() |> len())

fn evens(source: Stream[num]) -> Stream[num] {
  return source.filter(fn(n: num) => n % 2 == 0)
}
let words = counting(1)
  |> evens()
  .take(3)
  .collect()
print(words)

# A named argument still names a parameter, because splicing only fills
# the first positional slot.
fn label(value: num, prefix: str) -> str {
  return prefix + str(value)
}
print(42 |> label(prefix: "n="))

# The subject can be any expression, and a piped call is an ordinary
# expression in turn.
print([3, 1, 2].sort() |> len())
print([[1, 2] |> len(), [3] |> len()])
