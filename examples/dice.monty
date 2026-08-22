# Distributions with no models involved. Run: just run examples/dice.monty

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
