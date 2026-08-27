# The checker runs over the whole file first, so nothing prints.

print("never reached")
let n: num = "not a number"
fn f(x: num) -> str {
  return x
}
f("wrong kind")
