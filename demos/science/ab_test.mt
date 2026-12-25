# An A/B test answered with a posterior. The program asks how likely the new
# page is to be better, and by how much, before it says to ship.
# Run: monty run demos/science/ab_test.mt

use "stats"

type Arm = {
  name: str,
  visitors: num,
  sales: num,
}

type Verdict = "ship" or "keep testing" or "drop"

# Synthetic counts.
let old: Arm = {name: "old", visitors: 4000, sales: 312}
let new: Arm = {name: "new", visitors: 4100, sales: 389}

fn rate(arm: Arm) -> Dist[num] {
  return stats.posterior_proportion(arm.sales, arm.visitors)
}

## A lift under [worth] does not pay for the change.
fn decide(before: Arm, after: Arm, worth: num = 0.05) -> Verdict {
  let lift = rate(after) / rate(before) - 1
  if (lift > worth) @ 0.95 {
    return "ship"
  }
  if (lift < worth) @ 0.95 {
    return "drop"
  }
  return "keep testing"
}

fn percent(x: num) -> str => "${round(x * 100, 1)}%"

fn main() {
  let lift = rate(new) / rate(old) - 1
  for arm in [old, new] {
    print("${arm.name}: ${percent(mean(rate(arm)))} of ${arm.visitors} visitors bought")
  }
  print("lift: ${percent(mean(lift))}, give or take ${percent(sd(lift))}")
  print("chance the new page is better:  ", percent(p(lift > 0)))
  print("chance it is better by over 5%: ", percent(p(lift > 0.05)))
  print("verdict:", decide(old, new))
}

test "the same rates say more with more visitors" {
  let few = decide({name: "a", visitors: 100, sales: 10}, {name: "b", visitors: 100, sales: 14})
  let many = decide({name: "a", visitors: 10000, sales: 1000}, {name: "b", visitors: 10000, sales: 1400})
  assert few == "keep testing"
  assert many == "ship"
}

test "no lift is dropped" {
  assert decide(old, {...old, visitors: 400000, sales: 31200}, worth: 0.15) == "drop"
}

test "the posterior has the beta's mean" {
  # (successes + 1) / (trials + 2)
  assert mean(rate(old)) near 313 / 4002 within 0.0005
}
