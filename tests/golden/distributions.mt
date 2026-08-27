# Distributions are values. Everything here rides the seeded generator,
# so the numbers below are a fingerprint of the sampler, not a fact
# about probability.

let die = choice([1, 2, 3, 4, 5, 6])
let two = die + choice([1, 2, 3, 4, 5, 6])
print("mean:", mean(two), "sd:", sd(two))
print("p(>= 10):", p(two >= 10))
print("p(== 7):", p(two == 7))
print(hist(two))
print(hist(gauss(0, 1)))

let height = gauss(170, 10)
print("gauss mean:", mean(height), "sd:", sd(height))
print("p(over 180):", p(height > 180))

let commute = 20 to 40
print("commute mean:", mean(commute))
print("p(over 35):", p(commute > 35))

print("correlated self-difference sd:", sd(height - height))

let tall = height > 180
print("p(tall):", p(tall))
print("mean given tall:", mean(height | tall))
print("p(very tall given tall):", p(height > 190 | tall))

if (height > 140) @ 0.99 {
  print("almost surely over 140")
}
if (height > 250) @ 0.99 {
  print("unreachable")
} else {
  print("not almost surely over 250")
}

print("arithmetic lifts:", mean(die * 2), mean(die + 10), mean(-die))
print("comparison chain:", p(die > 2 and die < 5))

let biased = choice([1, 1, 1, 2])
print("biased mean:", mean(biased), "p(1):", p(biased == 1))

print(die)
print(height)
print(tall)
