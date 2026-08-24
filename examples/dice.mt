# Distributions with no models involved. Run: just run examples/dice.mt

let die = choice([1, 2, 3, 4, 5, 6])
let two = die + choice([1, 2, 3, 4, 5, 6])

print("mean of two dice:", mean(two))
hist(two)

# Comparisons on distributions give evidence, not bools.
let lucky = two >= 10
print("p(>= 10):", p(lucky))

# Branching needs a confidence level. This is the whole experiment.
if (two >= 2) @ 0.99 {
  print("two dice are almost surely at least 2")
}

# Reuse is correlated, so d - d is exactly zero.
let d = gauss(100, 15)
print("sd of d - d:", sd(d - d))

test "two dice never leave their range" {
  # Distributions are seeded per test, so this is reproducible.
  assert p(two >= 2) == 1
  assert p(two <= 12) == 1
}

test "the mean of two fair dice is seven, near enough" {
  assert mean(two) > 6.5
  assert mean(two) < 7.5
}

test "reuse stays correlated, so a value minus itself is exactly zero" {
  assert sd(d - d) == 0
}

test "a probability lands where it should" for {at_least, want} in [
  {at_least: 2, want: 1},
  {at_least: 13, want: 0},
] {
  assert p(two >= at_least) == want
}

test "branching on evidence needs a confidence level" {
  # (two >= 2) is Dist[bool]; @ collapses it to a bool.
  assert (two >= 2) @ 0.99
  assert not ((two >= 12) @ 0.99)
}
