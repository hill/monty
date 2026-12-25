# How much does a positive test mean? Uncertain inputs stay uncertain until
# the program says how sure it has to be.
# Run: monty run demos/science/screening.mt

let prevalence = 0.005 to 0.02
let sensitivity = 0.85 to 0.95
let false_positive = 0.03 to 0.07

## The chance that someone who tested positive has the condition.
fn after_positive(prior: Dist[num], hit: Dist[num], miss: Dist[num]) -> Dist[num] {
  return prior * hit / (prior * hit + (1 - prior) * miss)
}

let once = after_positive(prevalence, sensitivity, false_positive)
let twice = after_positive(once, sensitivity, false_positive)

fn main() {
  print("after one positive: ", round(mean(once), 2))
  print("after two positives:", round(mean(twice), 2))
  print(hist(twice))

  if (once > 0.5) @ 0.95 {
    print("one test is enough")
  } else {
    print("one test is not enough")
  }
}

test "a second positive raises the estimate" {
  assert (twice > once) @ 0.99
}

test "one positive leaves it unlikely" {
  assert (once < 0.5) @ 0.95
}
