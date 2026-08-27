# How each type shape prints when it appears in a mismatch.

fn wants(x: {a: num, b: str[]}) -> num {
  return x.a
}
fn takes(f: fn(num) -> str) -> str {
  return f(1)
}
let opt: num? = 1
let s: str = opt
print(wants({a: "no", b: [1]}), takes(fn(n: num) => n), s)
