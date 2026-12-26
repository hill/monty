# An outbreak in a village of 200, one infection and one recovery at a time.
# Chance ends half the outbreaks before they start, which the smooth equations
# in epidemic.mt cannot show. The village and its rates are made up.
# Run: monty run demos/science/village.mt

use "math"

type Village = {
  well: num where it >= 0,
  ill: num where it >= 0,
  over: num where it >= 0,
}

type Outbreak = {
  size: num,
  days: num,
}

let people = 200
let spread = 0.4
let recovery = 0.2

fn chance() -> num {
  return sample(uniform(0, 1))
}

## Gillespie's method. The wait for the next event is exponential, and each
## event is an infection or a recovery in proportion to its rate.
fn outbreak() -> Outbreak {
  let v = {well: people - 1, ill: 1, over: 0} as Village
  let day = 0
  while v.ill > 0 {
    let infect = spread * v.well * v.ill / people
    let total = infect + recovery * v.ill
    day = day - math.log(1 - chance()) / total
    if chance() < infect / total {
      v = {well: v.well - 1, ill: v.ill + 1, over: v.over} as Village
    } else {
      v = {well: v.well, ill: v.ill - 1, over: v.over + 1} as Village
    }
  }
  return {size: v.over, days: day}
}

## The share of a large population that a full outbreak reaches, from the
## final size equation of Kermack and McKendrick, z = 1 - exp(-R z).
fn final_share(r: num) -> num {
  let z = 1
  for _ in range(100) {
    z = 1 - math.exp(-r * z)
  }
  return z
}

fn main() {
  seed(5)
  let runs = Table(range(1000).map(fn(_) => outbreak()))
  let took_off = runs[runs.size >= people / 10]
  print("died out early: ${round((1 - len(took_off) / len(runs)) * 100)}% of outbreaks")
  print("the rest reached ${round(took_off.size.mean())} people, give or take ${round(took_off.size.sd())}")
  print("and lasted ${round(took_off.days.median())} days in the middle case")
  print("the smooth equations say ${round(final_share(spread / recovery) * people)} people, every time")
}

test "an outbreak ends with everybody well or over it" {
  seed(1)
  assert range(50).map(fn(_) => outbreak()).all(fn(o) => o.size >= 1 and o.size <= people)
}

test "chance stops one outbreak in R" {
  seed(2)
  let small = range(1000).map(fn(_) => outbreak()).count(fn(o) => o.size < people / 10)
  assert small / 1000 near recovery / spread within 0.06
}

test "a full outbreak is close to the final size equation" {
  seed(3)
  let sizes = range(400).map(fn(_) => outbreak().size).filter(fn(n) => n >= people / 10)
  assert sizes.mean() / people near final_share(spread / recovery) within 0.04
}
