# A magnet that loses its magnetism as it warms. The two-dimensional Ising
# model, sampled by the Metropolis rule, against Onsager's exact answer.
# Run: monty run demos/science/magnet.mt

use "math"

let size = 16
let critical = 2 / math.log(1 + math.sqrt(2))

## One sweep offers every site, on average, one chance to flip.
fn sweep(grid: num[][], temperature: num) -> num[][] {
  let next = grid.map(fn(row) => row.map(fn(spin) => spin))
  for _ in range(size * size) {
    let i = floor(sample(uniform(0, size)))
    let j = floor(sample(uniform(0, size)))
    let beside = next[i][(j + 1) % size] + next[i][(j - 1) % size]
    let around = beside + next[(i + 1) % size][j] + next[(i - 1) % size][j]
    let cost = 2 * next[i][j] * around
    if cost <= 0 or sample(uniform(0, 1)) < math.exp(-cost / temperature) {
      next[i][j] = -next[i][j]
    }
  }
  return next
}

## The average size of the magnetisation per site, after a warm-up.
fn magnetisation(temperature: num, sweeps: num) -> num {
  let grid = range(size).map(fn(_) => range(size).map(fn(_) => 1))
  let seen: num[] = []
  for k in range(sweeps) {
    grid = sweep(grid, temperature)
    if k >= sweeps / 4 {
      seen.push(abs(grid.flatten().mean()))
    }
  }
  return seen.mean()
}

## Onsager's result for an endless grid, published by Yang in 1952.
fn exact(temperature: num) -> num {
  if temperature >= critical {
    return 0
  }
  let sinh = (math.exp(2 / temperature) - math.exp(-2 / temperature)) / 2
  return (1 - sinh ** -4) ** 0.125
}

fn main() {
  seed(2)
  print("warmth  here  endless grid")
  for t in [1.5, 2, critical, 3, 4] {
    print(str(t, 2).pad_start(6), str(magnetisation(t, 400), 2).pad_start(5), str(exact(t), 2).pad_start(6))
  }
}

test "a cold magnet agrees with Onsager" {
  seed(1)
  assert magnetisation(1.5, 200) near exact(1.5) within 0.01
  assert magnetisation(2, 400) near exact(2) within 0.02
}

test "a hot one is hardly magnetic" {
  seed(1)
  assert magnetisation(5, 200) < 0.2
}
