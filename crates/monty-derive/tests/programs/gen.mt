@derive(Gen)
type Range = {
  low: num where it >= 0 and it == floor(it),
  high: num where it >= low,
  name: str where len(it) <= 3,
}

@derive(Gen)
type Die = num where it >= 1 and it <= 6 and it == floor(it)

test "made-up values fit" {
  let all = range(300).map(fn(_: num) => Range.draw())
  assert all.all(fn(r: Range) => r.high >= r.low and len(r.name) <= 3)
  let rolls = range(300).map(fn(_: num) => Die.draw())
  assert rolls.unique().sort() == [1, 2, 3, 4, 5, 6]
}

test "a die is never out of range" for d in Die.gen() {
  assert d >= 1 and d <= 6
}
