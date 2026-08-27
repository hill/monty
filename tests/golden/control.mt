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
