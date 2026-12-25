# Gravity from a pendulum, with every measurement carrying its own doubt. The
# units are checked before the run, and the doubt is followed through it.
# Run: monty run demos/science/pendulum.mt

use "math"

let metre: num[m] = 1
let second: num[s] = 1

# Synthetic readings: a string measured to 2 mm, and ten swings timed by hand.
let length = gauss(0.994, 0.002) * metre
let ten_swings = gauss(20, 0.1) * second

fn gravity(length: Dist[num[m]], period: Dist[num[s]]) -> Dist[num[m/s^2]] {
  return 4 * math.pi * math.pi * length / (period * period)
}

## The share of the variance in g that is left when one input is exact.
fn share_left(all: Dist[num[m/s^2]], without: Dist[num[m/s^2]]) -> num {
  let ratio = sd(without) / sd(all)
  return ratio * ratio
}

fn main() {
  let period = ten_swings / 10
  let g = gravity(length, period)
  print("g = ${round(mean(g) as num, 2)} m/s2, give or take ${round(sd(g) as num, 2)}")
  let low: num[m/s^2] = 9.71
  let high: num[m/s^2] = 9.91
  print("chance g is within 0.1 of 9.81:", round(p(g > low and g < high), 2))
  let exact_time = gravity(length, period * 0 + mean(period))
  print("the ruler accounts for ${round(share_left(g, exact_time) * 100)}% of the variance")
  let one_swing = gravity(length, gauss(2, 0.1) * second)
  print("timing one swing in place of ten: give or take ${round(sd(one_swing) as num, 2)}")
}

test "relative errors add in quadrature" {
  let g = gravity(length, ten_swings / 10)
  let ruler = 0.002 / 0.994
  let clock = 2 * 0.1 / 20
  assert sd(g) / mean(g) near math.sqrt(ruler * ruler + clock * clock) within 0.0008
}

test "the answer is near the standard value" {
  assert mean(gravity(length, ten_swings / 10)) as num near 9.81 within 0.03
}
