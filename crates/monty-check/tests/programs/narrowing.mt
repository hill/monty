type L = {v: num, next: L?}
type R = {tax: num?, tip: num?}
fn f(r: R) -> num => r.tax ?? 0
fn some(n: num) -> num? => if n > 2 { n } else { missing }
test "an assignment is judged by the declared type" {
  let best: num? = missing
  if best == missing { best = 3 }
  assert best + 1 == 4
  best = missing
  assert best == missing
  for x in [1, 5, 2] {
    if best == missing or x > best { best = x }
  }
  assert (best ?? 0) == 5
  let at: L? = {v: 1, next: {v: 2, next: missing}}
  let sum = 0
  while at != missing {
    sum = sum + at.v
    at = at.next
  }
  assert sum == 3
  assert at == missing
  let r: R = {tax: missing, tip: 2}
  if r.tax != missing and r.tip != missing { assert r.tax + r.tip > 0 }
  if r.tax == missing { r.tax = 4 }
  assert f(r) == 4
  if r.tax != missing { assert f(r) == 4
    r.tax = missing
    assert (r.tax ?? 1) == 1 }
  let y = some(3)
  if y != missing {
    if y > 1 { y = 9 }
    assert y + 1 == 10
    if y > 100 { y = missing } else { assert y + 1 == 10 }
    assert (y ?? 0) == 9
  }
}

test "neighbouring local functions call each other" {
  fn even(n: num) -> bool => if n == 0 { true } else { odd(n - 1) }
  fn odd(n: num) -> bool => if n == 0 { false } else { even(n - 1) }
  assert even(10)
  assert odd(7)
}
