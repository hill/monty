# A dot that finds no method falls back to a function in scope, so a
# program's own helpers chain left to right the way built-in ones do.

type Order = {
  id: str,
  total: num,
}

fn twice(n: num) -> num {
  return n * 2
}

fn shout(text: str, times: num) -> str {
  return (text.upper() + "! ").repeat(times).trim()
}

fn label(value: num, prefix: str) -> str {
  return prefix + str(value)
}

fn worth(o: Order) -> num {
  return o.total
}

print((3).twice())
print((3).twice().twice().twice())
print("hey".shout(2))
print([1, 2, 3].len().twice())

# A named argument names a parameter, because the dot only fills the
# first positional slot.
print((42).label(prefix: "n="))

# A builtin is a name in the same scope, so it answers the same way.
print([3, 1, 2].len())
print((-4).abs())
print([1, 2, 3].sum().twice())
print("abc".chars().len())

# The method tables win, so declaring a function cannot change what a
# method already means. A pipe never looks at a method, so it is how you
# reach the function instead.
fn sort(xs: num[]) -> str {
  return "the free one"
}
print([2, 1].sort())
print([2, 1] |> sort())

# A record field holding a function still wins over a function in scope.
fn describe(o: Order) -> str {
  return "from scope"
}
let card = {id: "a", describe: fn() -> str { return "from the field" }}
print(card.describe())

# A local holding a closure answers too, since it is only a name in
# scope like any other.
let triple = fn(n: num) -> num { return n * 3 }
print((5).triple())

let orders: Order[] = [{id: "a", total: 3}, {id: "b", total: 4}]
print(orders[0].worth().twice())
print(orders.sum_by(worth))
