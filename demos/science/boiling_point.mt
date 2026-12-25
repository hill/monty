# Forbes carried a kettle up the Alps to learn whether the temperature water
# boils at could stand in for a barometer. The residuals find one bad reading.
# Run: monty run demos/science/boiling_point.mt [fit.svg]

use "math"
use "plot"
use "stats"
use "sys"

type Reading = {
  boils: num,
  pressure: num,
}

# Degrees Fahrenheit and inches of mercury, from Forbes (1857), as given in
# Weisberg, Applied Linear Regression.
let readings: Table[Reading] = Table({boils: [194.5, 194.3, 197.9, 198.4, 199.4, 199.9, 200.9, 201.1, 201.4, 201.3, 203.6, 204.6, 209.5, 208.6, 210.7, 211.9, 212.2], pressure: [20.79, 20.79, 22.4, 22.67, 23.15, 23.35, 23.89, 23.99, 24.02, 24.01, 25.14, 26.57, 28.49, 27.76, 29.04, 29.88, 30.06]})

## Pressure is exponential in temperature, so its logarithm is a line.
fn fit(t: Table[Reading]) -> stats.LinearModel {
  return stats.ols(t.pressure.map(math.log), t, using: ["boils"])
}

## How far each reading sits from the line, in standard deviations.
fn standardised(model: stats.LinearModel) -> num[] {
  return model.residuals.map(fn(r: num) => r / model.sigma)
}

fn suspects(model: stats.LinearModel) -> num[] {
  let far = standardised(model)
  return range(len(far)).filter(fn(i: num) => abs(far[i]) > 3)
}

fn chart(model: stats.LinearModel) -> plot.Plot {
  let points = plot.scatter(readings.boils.list(), standardised(model), title: "Forbes's kettle", x_label: "boiling point, F", y_label: "residual, standard deviations")
  return points.rule(y: 0).rule(y: 3, label: "suspect")
}

fn main() {
  let all = fit(readings)
  print(chart(all))
  for i in suspects(all) {
    print("reading ${i + 1} is suspect: ${readings[i].pressure} inHg at ${readings[i].boils} F")
  }
  let kept = Column(range(len(readings)).filter(fn(i: num) => not i in suspects(all)))
  let model = fit(readings[kept])
  print("scatter about the line: ${all.sigma} with every reading, ${model.sigma} without it")
  let camp = stats.predict(model, {boils: [190]}, single: true)
  let inches = [camp.low, camp.value, camp.high].map(fn(x: num[]) => round(math.exp(x[0]), 2))
  print("water boiling at 190 F means ${inches[1]} inHg, from ${inches[0]} to ${inches[2]}")
  for path in sys.args() {
    chart(all).save(path)
  }
}

test "the twelfth reading is the odd one out" {
  assert suspects(fit(readings)) == [11]
}

test "the published slope" {
  # Weisberg fits 100 * log10(pressure) and finds 0.895.
  assert fit(readings).terms[1].estimate * 100 / math.log(10) near 0.895 within 0.001
}
