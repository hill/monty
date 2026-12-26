# A program names what it reaches outside itself, and a layer answers. This
# thermometer is made up. It reads with some noise, and may drift.

use "stats"

service Thermometer {
  fn celsius() -> num
}

layer Drifting(start: num, by: num): Thermometer {
  let taken = [0]

  fn celsius() -> num {
    taken[0] = taken[0] + 1
    return start + by * taken[0] + sample(gauss(0, 0.05))
  }
}

## How much warmer the later readings are, with a 95% interval.
fn drift(n: num) -> stats.Estimate {
  let seen = range(n * 2).map(fn(_: num) => Thermometer.celsius())
  return stats.t_test_two(seen[n:], seen[:n]).effect
}

fn report(name: str) {
  let d = drift(8)
  let verdict = if d.low > 0 { "drifts" } else { "no sign of drift" }
  print("${name}: ${verdict}, ${round(d.low, 2)} to ${round(d.high, 2)} degrees")
}

provide Drifting(20, 0) {
  report("the first")
}
provide Drifting(20, 0.02) {
  report("the second")
}
