# Back of the napkin: what does it cost to train a small language model?
# Nothing here is measured. Every input is a stated 90% interval, and the
# arithmetic carries the uncertainty through to the answer honestly.
# Run: just run examples/napkin.mt

# The four things nobody knows exactly, as ranges.
let params_b = 1.5 to 4  # model size, billions of parameters
let tokens_b = 30 to 120  # training tokens, billions
let tflops = 200 to 450  # useful TFLOPs per GPU, utilisation included
let price = 2 to 4.5  # dollars per GPU-hour

# Chinchilla's rule of thumb: about 6 FLOPs per parameter per token.
# params_b * tokens_b is in units of 1e18 FLOPs, and a TFLOP is 1e12,
# so the exponents cancel to a factor of a million.
let flops_e18 = 6 * params_b * tokens_b
let gpu_hours = flops_e18 * 1000000 / tflops / 3600
let cost = gpu_hours * price

print("gpu hours:", mean(gpu_hours))
print("mean cost: $", mean(cost))
print("p(cost > $5k):", p(cost > 5000))
print("p(cost > $5k | a big token budget):", p(cost > 5000 | tokens_b > 90))
hist(cost)

# Correlation survives the arithmetic. A world with expensive GPUs is the
# same world in every line that mentions the price.
let budget_gap = cost - gpu_hours * price
print("gap between two spellings of the same cost:", sd(budget_gap))

# Wall-clock time on a small cluster.
let gpus = 8 to 32
let days = gpu_hours / gpus / 24
print("p(done inside a week):", p(days < 7))

test "the napkin holds together" {
  assert mean(cost) > 500
  assert mean(cost) < 50000
  assert sd(budget_gap) == 0
  assert p(cost > 0) == 1
}

test "more tokens cost more" {
  assert mean(cost | tokens_b > 90) > mean(cost | tokens_b < 60)
}

test "the interval brackets the point estimate" {
  # A single guess would be one number; the estimate owns its spread.
  let point = 6 * 2.5 * 75 * 1000000 / 325 / 3600 * 3.25
  assert p(cost > point) > 0.2
  assert p(cost > point) < 0.8
}
