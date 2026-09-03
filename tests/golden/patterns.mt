# Every pattern kind a match arm accepts.

fn word(n: num) -> str {
  return match n {
    0           => "zero"
    1           => "one"
    2 or 3 or 4 => "a few"
    x if x < 0  => "negative"
    _           => "lots"
  }
}
for n in [-1, 0, 1, 3, 99] {
  print(n, word(n))
}

fn shape(xs: num[]) -> str {
  return match xs {
    []               => "none"
    [only]           => "just ${only}"
    [a, b]           => "pair ${a} ${b}"
    [first, ...rest] => "${first} then ${len(rest)} more"
  }
}
for xs in [[], [7], [1, 2], [1, 2, 3, 4]] {
  print(shape(xs))
}

fn route(r: {total: num, vendor: str}) -> str {
  return match r {
    {vendor: "ACME", total: t} if t > 100 => "acme-large-${t}"
    {vendor: "ACME"}                      => "acme-small"
    {vendor: v, total: 0}                 => "${v}-free"
    {vendor: v}                           => "other-${v}"
  }
}
print(route({vendor: "ACME", total: 2000}))
print(route({vendor: "ACME", total: 5}))
print(route({vendor: "Bob", total: 0}))
print(route({vendor: "Bob", total: 9}))

fn opt(t: num?) -> num {
  return match t {
    missing => -1
    x       => x + 1
  }
}
let none: num? = missing
let some: num? = 41
print(opt(none), opt(some))

fn flag(b: bool) -> str {
  return match b {
    true  => "yes"
    false => "no"
  }
}
print(flag(true), flag(false))

type Currency = "USD" or "AUD" or "EUR"
fn symbol(c: Currency) -> str {
  return match c {
    "USD" => "$"
    "AUD" => "A$"
    "EUR" => "E"
  }
}
print(symbol("USD"), symbol("AUD"), symbol("EUR"))

fn depth(r: {a: {b: num}}) -> num {
  return match r {
    {a: {b: 0}} => -1
    {a: {b: n}} => n
  }
}
print(depth({a: {b: 0}}), depth({a: {b: 7}}))

print(match "hello" {
  "hi"    => 1
  "hello" => 2
  _       => 3
})

print(match [[1], [2, 3]] {
  [[a], _] => "nested list pattern bound ${a}"
  _        => "fell through"
})
