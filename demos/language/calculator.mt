# A calculator small enough to read in one sitting. Text becomes words, and
# precedence climbing turns the words into a number.
# Run: echo "2 * (3 + 4) ^ 2" | monty run demos/language/calculator.mt

type Reader = {
  words: str[],
  at: num,
}

## How tightly a sign holds its two sides, and 0 for anything else.
fn strength(word: str) -> num {
  return match word {
    "+" or "-" => 1
    "*" or "/" => 2
    "^"        => 3
    _          => 0
  }
}

fn take(r: Reader) -> str {
  if r.at >= len(r.words) {
    fail("the line ends too soon")
  }
  r.at = r.at + 1
  return r.words[r.at - 1]
}

## One number, or anything a sign or a bracket makes into one.
fn value(r: Reader) -> num {
  let word = take(r)
  if word == "-" {
    return -climb(r, 3)
  }
  if word != "(" {
    return num(word)
  }
  let inside = climb(r, 1)
  if take(r) != ")" {
    fail("a bracket is never closed")
  }
  return inside
}

## Everything joined by signs at least this strong.
fn climb(r: Reader, least: num) -> num {
  let left = value(r)
  while r.at < len(r.words) and strength(r.words[r.at]) >= least {
    let sign = take(r)
    let own = strength(sign)
    let right = climb(r, if sign == "^" { own } else { own + 1 })
    left = match sign {
      "+" => left + right
      "-" => left - right
      "*" => left * right
      "/" => left / right
      _   => left ** right
    }
  }
  return left
}

## Works out a line of arithmetic.
fn evaluate(line: str) -> num => climb({words: line.find_all("[0-9.]+|[-+*/^()]"), at: 0}, 1)

fn main() {
  for line in stdin() {
    print(evaluate(line))
  }
}

test "arithmetic" for {line, want} in [
  {line: "1 + 2 * 3", want: 7},
  {line: "(1 + 2) * 3", want: 9},
  {line: "10 - 4 - 3", want: 3},
  {line: "2 ^ 3 ^ 2", want: 512},
  {line: "-2 ^ 2", want: -4},
  {line: "7 / 2", want: 3.5},
] {
  assert evaluate(line) == want
}

test "a line with something missing is an error" {
  assert fails {
    evaluate("2 *")
  }
  assert fails {
    evaluate("(2 + 1")
  }
}
