# if, else, else if, for, while, break, continue, and blocks as expressions.

let n = 5
if n > 3 {
  print("gt 3")
}
if n > 10 {
  print("unreachable")
} else {
  print("else ran")
}
if n < 0 {
  print("neg")
} else if n == 5 {
  print("exactly five")
} else {
  print("other")
}

for x in [1, 2, 3] {
  print("for", x)
}
for c in "abc" {
  print("char", c)
}
for x in [] {
  print("never")
}

let seen = 0
for x in [1, 2, 3, 4, 5] {
  if x == 4 {
    break
  }
  if x % 2 != 0 {
    seen = seen + x
  }
}
print("seen", seen)

let odds = 0
for x in [1, 2, 3, 4, 5] {
  if x % 2 == 0 {
    continue
  }
  odds = odds + x
}
print("continue", odds)

let i = 0
let total = 0
while i < 5 {
  i = i + 1
  total = total + i
}
print("while", i, total)

while false {
  print("never")
}

let outer = 0
for a in [1, 2] {
  for b in [1, 2, 3] {
    if b == 2 {
      break
    }
    outer = outer + 1
  }
}
print("nested break", outer)

for {name, qty} in [{name: "a", qty: 1}, {name: "b", qty: 2}] {
  print("destructured", name, qty)
}

let value = match n > 0 {
  true  => "positive"
  false => "negative"
}
print(value)

let block = match true {
  _ => {
    let a = 2
    let b = 3
    a * b
  }
}
print("block", block)

let fee = if 12 > 10 { 20 } else { 5 }
print("fee", fee)
print(if false { "no" } else if true { "yes" } else { "never" })
let label: str? = missing
print(if label == missing { "unnamed" } else { label })

# A branch that always departs takes its narrowing with it, so what
# follows the if reads under the other branch's alone.
fn shout(text: str?) -> str {
  if text == missing {
    return "?"
  }
  return text.upper()
}
print(shout("hi"), shout(missing))

fn width(text: str?) -> num {
  if text == missing {
    fail("no text")
  }
  return len(text)
}
print(width("four"))

let lookup: Map[num, str] = Map()
lookup[1] = "a"
lookup[3] = "ccc"
for key in [1, 2, 3] {
  let name = lookup.get(key)
  if name == missing {
    continue
  }
  print("name", len(name))
}
