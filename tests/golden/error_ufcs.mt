# A dot that finds neither a method nor a function in scope.

fn twice(n: num) -> num {
  return n * 2
}

let total = 3

print([1, 2].nope())
print([1, 2].total())
print("abc".twice())
print((3).twice(1, 2))
print((3).twice(prefix: "n="))
