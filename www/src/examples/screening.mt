# What does a positive test mean? The three rates are made up, and each is a
# 90% interval because nobody knows them exactly.
let prevalence = 0.005 to 0.02
let sensitivity = 0.85 to 0.95
let false_positive = 0.03 to 0.07

fn after_positive(prior: Dist[num]) -> Dist[num] {
  return prior * sensitivity / (prior * sensitivity + (1 - prior) * false_positive)
}

let once = after_positive(prevalence)
let twice = after_positive(once)

print("ill after one positive: ", round(mean(once), 2))
print("ill after two positives:", round(mean(twice), 2))

if (twice > 0.5) @ 0.95 {
  print("two are enough to act on")
} else {
  print("two are not enough to act on")
}

twice
