# Efron's first example of the bootstrap. Fifteen law schools give one
# correlation, and resampling the schools says how far to trust it.
# Run: monty run demos/science/law_school.mt

use "plot"
use "stats"

type School = {
  lsat: num,
  gpa: num,
}

# Average test score and grade of each entering class, from Efron and
# Tibshirani, An Introduction to the Bootstrap (1993), table 3.1.
let schools: Table[School] = Table({lsat: [576, 635, 558, 578, 666, 580, 555, 661, 651, 605, 653, 575, 545, 572, 594], gpa: [3.39, 3.3, 2.81, 3.03, 3.44, 3.07, 3, 3.43, 3.36, 3.13, 3.12, 2.74, 2.76, 2.88, 2.96]})

## The correlation among the schools in these rows. A row may repeat.
fn correlation(rows: num[]) -> num {
  let picked = schools[Column(rows)]
  return stats.cor(picked.lsat, picked.gpa)
}

let everyone = range(len(schools))

fn main() {
  let found = stats.bootstrap(everyone, correlation)
  let fisher = stats.cor_test(schools.lsat, schools.gpa).effect
  print("correlation: ${round(found.value, 3)}")
  print("bootstrap interval: ${round(found.low, 2)} to ${round(found.high, 2)}")
  print("normal theory:      ${round(fisher.low, 2)} to ${round(fisher.high, 2)}")
  print(plot.scatter(schools.lsat.list(), schools.gpa.list(), x_label: "LSAT", y_label: "GPA"))
}

test "the correlation in the book" {
  assert correlation(everyone) near 0.776 within 0.001
}

test "the interval is wide and leans down" {
  let found = stats.bootstrap(everyone, correlation)
  assert found.low < 0.5
  assert found.high < 0.97
  assert found.value - found.low > found.high - found.value
}
