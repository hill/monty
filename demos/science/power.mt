# How many people does a study need? Run it many times on a computer first,
# and count how often it would find an effect that is really there.
# Run: monty run demos/science/power.mt

use "stats"

let studies = 400

fn people(count: num, shift: num) -> num[] {
  return range(count).map(fn(_: num) => sample(gauss(shift, 1)))
}

## The share of simulated studies that reach p < 0.05, with [each] people in
## each arm and a true effect of [effect] standard deviations.
fn power(each: num, effect: num) -> Dist[num] {
  let hits = range(studies).count(fn(_: num) => stats.t_test_two(people(each, effect), people(each, 0)).p < 0.05)
  return stats.posterior_proportion(hits, studies)
}

fn main() {
  print("effect of half a standard deviation, ${studies} simulated studies each")
  let sizes = [20, 40, 64, 80, 100]
  let found = sizes.map(fn(each: num) => power(each, 0.5))
  for i in range(len(sizes)) {
    let bar = "#".repeat(round(mean(found[i]) * 40))
    print("${str(sizes[i]).pad_start(4)} per arm  ${bar.pad_end(40)} ${round(mean(found[i]) * 100)}%")
  }
  let enough = range(len(sizes)).find(fn(i: num) => (found[i] > 0.8) @ 0.95)
  if enough != missing {
    print("${sizes[enough]} per arm is the first size sure to pass 80%")
  }
}

test "sixty four per arm gives power of 0.8" {
  # Cohen, Statistical Power Analysis (1988), table 2.4.1.
  assert mean(power(64, 0.5)) near 0.8 within 0.07
}

test "with no effect one study in twenty is wrong" {
  assert mean(power(30, 0)) near 0.05 within 0.04
}
