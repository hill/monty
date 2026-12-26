# One radioactive kind turns into a second, which turns into something stable. A
# counter sees only the second. Its counts rise and fall, and hold two unknown
# half-lives. Which half-life belongs to which kind?
#
# The counts are made up here, from half-lives of 3 and 27 minutes, about those
# of polonium-218 and lead-214. The program is not told which is which.
# Run: monty run demos/elucidation/decay.mt

use "fit"
use "infer"
use "math"

## Half-lives in minutes, and how many atoms of the first kind there were.
type Chain = {
  first: num[min],
  second: num[min],
  atoms: num,
}

let times = range(1, 41).map(fn(i) => (3 * i) as num[min])
let truth: Chain = {first: 3, second: 27, atoms: 20000}

fn rate(half_life: num[min]) -> num[1/min] => math.log(2) / half_life

## Decays of the second kind in one minute, by Bateman's formula.
fn second_kind(c: Chain, t: num[min]) -> num[1/min] {
  let a = rate(c.first)
  let b = rate(c.second)
  return c.atoms * a * b / (b - a) * (math.exp(-a * t) - math.exp(-b * t))
}

## Decays of the first kind in one minute.
fn first_kind(c: Chain, t: num[min]) -> num[1/min] {
  return c.atoms * rate(c.first) * math.exp(-rate(c.first) * t)
}

let minute: num[min] = 1

fn counts(of: fn(Chain, num[min]) -> num[1/min]) -> num[] {
  return times.map(fn(t) => sample(infer.poisson(of(truth, t) * minute)))
}

## The best fit that starts from one of the two orders and stays in it.
fn from_order(seen: num[], quick_first: bool) -> fit.Fit[Chain] {
  let quick: Chain = {first: 5, second: 20, atoms: 10000}
  let slow: Chain = {first: 20, second: 5, atoms: 100000}
  return fit.likelihood(
    fn(c: Chain) => times.map(fn(t) => infer.poisson(second_kind(c, t) * minute)),
    seen,
    if quick_first { quick } else { slow },
    tries: 1,
  )
}

fn main() {
  seed(11)
  let second = counts(second_kind)
  let quick = from_order(second, true)
  let slow = from_order(second, false)
  print("counting the second kind only\n")
  for f in [quick, slow] {
    let c = fit.trusted(f)
    print("  first ${round(c.first / minute, 1)} min, second ${round(c.second / minute, 1)} min, log likelihood ${round(f.log_likelihood, 3)}")
  }
  print("\nThe two orders fit equally well. Counting for longer would not part them.\n")
  let c = settled(second, counts(first_kind))
  print("counting the first kind as well\n")
  print("  first ${c.first / minute} min")
  print("  second ${c.second / minute} min")
  print("  chance that the first is the quick one: ${p(c.first < c.second)}")
}

## Both kinds counted, which only one order can explain.
fn settled(second: num[], first: num[]) -> Dist[Chain] {
  let priors: Dist[Chain] = {first: (1 to 100) as Dist[num[min]], second: (1 to 100) as Dist[num[min]], atoms: 1000 to 1000000}
  let model = fn(c: Chain) => times.map(fn(t) => infer.poisson(second_kind(c, t) * minute)) + times.map(fn(t) => infer.poisson(first_kind(c, t) * minute))
  return infer.trusted(infer.posterior(priors, model, second + first))
}

test "one counter leaves two answers and two counters leave one" {
  seed(11)
  let second = counts(second_kind)
  let quick = from_order(second, true)
  let slow = from_order(second, false)
  assert quick.log_likelihood near slow.log_likelihood within 1e-6
  let a = fit.trusted(quick)
  let b = fit.trusted(slow)
  assert a.first near b.second within 0.001 as num[min]
  assert a.second near b.first within 0.001 as num[min]
  # They agree on everything but the order, even on how much there was.
  assert b.atoms near a.atoms within 1

  let c = settled(second, counts(first_kind))
  assert (c.first < c.second) @ 0.99
  assert abs(mean(c.first) - truth.first) < 3 * sd(c.first)
  assert abs(mean(c.second) - truth.second) < 3 * sd(c.second)
}
