# Forbes carried a kettle up the Alps to learn whether the temperature water
# boils at could stand in for a barometer. One of his readings is wrong.
# Degrees F and inches of mercury, Forbes (1857), from Weisberg, Applied
# Linear Regression.

use "math"
use "plot"
use "stats"

let boils = [194.5, 194.3, 197.9, 198.4, 199.4, 199.9, 200.9, 201.1, 201.4, 201.3, 203.6, 204.6, 209.5, 208.6, 210.7, 211.9, 212.2]
let pressure = [20.79, 20.79, 22.4, 22.67, 23.15, 23.35, 23.89, 23.99, 24.02, 24.01, 25.14, 26.57, 28.49, 27.76, 29.04, 29.88, 30.06]

# Pressure is exponential in temperature, so its logarithm is a line.
let fit = stats.ols(pressure.map(math.log), {boils: boils})
let far = fit.residuals.map(fn(r: num) => r / fit.sigma)

for i in range(len(far)) {
  if abs(far[i]) > 3 {
    print("${pressure[i]} inHg at ${boils[i]} F is ${round(far[i], 1)} standard deviations off the line")
  }
}

plot.scatter(boils, far, x_label: "boiling point, F", y_label: "residual, standard deviations").rule(y: 0).rule(y: 3, label: "suspect")
