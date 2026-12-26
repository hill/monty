# %% [markdown] title
# # Forbes's kettle
#
# In the 1840s James Forbes boiled water on Alpine passes, to learn whether a
# thermometer could stand in for a barometer.^[A barometer was a metre of glass
# and mercury. Few of them came down a mountain in the state they went up.] He
# published 17 pairs of readings in 1857.
#
# If the vapour pressure of water follows Clausius and Clapeyron, then over a
# short range the logarithm of the pressure is close to a line in the boiling
# point $T$,
#
# $$ log p = a + b T + epsilon. $$

# %% setup
use "math"
use "plot"
use "stats"
# %% [markdown]
# ## The readings
#
# Degrees Fahrenheit and inches of mercury, from Forbes (1857), as given in
# Weisberg, *Applied Linear Regression*.

# %% readings
let readings = Table({boils: [194.5, 194.3, 197.9, 198.4, 199.4, 199.9, 200.9, 201.1, 201.4, 201.3, 203.6, 204.6, 209.5, 208.6, 210.7, 211.9, 212.2], pressure: [20.79, 20.79, 22.4, 22.67, 23.15, 23.35, 23.89, 23.99, 24.02, 24.01, 25.14, 26.57, 28.49, 27.76, 29.04, 29.88, 30.06]})
readings
# %% [markdown]
# ## A line through all of them

# %% fit
let whole = stats.ols(readings.pressure.map(math.log), readings, using: ["boils"])
whole
# %% [markdown]
# The fit looks very good, and that is the trap. The residuals show one reading
# that does not belong with the rest.

# %% residuals
let far = whole.residuals.map(fn(r: num) => r / whole.sigma)
plot.scatter(readings.boils.list(), far, x_label: "boiling point, F", y_label: "residual, standard deviations").rule(y: 0).rule(y: 3, label: "suspect")
# %% [markdown]
# ## Without the suspect
#
# Move the threshold to see what each choice leaves out.

# %% threshold
let threshold = slider(0.4, 4, value: 3, step: 0.1, label: "Drop readings beyond")
threshold
# %% kept
let kept = Column(range(len(far)).filter(fn(i: num) => abs(far[i]) <= threshold))
let model = stats.ols(readings[kept].pressure.map(math.log), readings[kept], using: ["boils"])
print("${len(kept)} of ${len(far)} readings kept, and a scatter of ${round(model.sigma, 5)} against ${round(whole.sigma, 5)}")
model
# %% [markdown]
# ## Reading the kettle
#
# A camp where water boils at 190 F has a pressure the line can predict, and
# the scatter about the line says how far to trust it.

# %% camp
let at_camp = stats.predict(model, {boils: [190]}, single: true)
let spread = (at_camp.high[0] - at_camp.low[0]) / 3.92
let log_pressure = gauss(at_camp.value[0], spread)
math.e ** log_pressure
# %% [markdown]
# ## Climbing by kettle
#
# In a still atmosphere at temperature $theta$ the height above the sea is
# $h = (R theta) / (M g) log(p_0 / p)$. The air at camp is taken to be 5 C,
# give or take 5. That is a guess and not one of Forbes's readings.

# %% height
let air = gauss(278, 5)
let metres = 8.314 * air / (0.02896 * 9.81) * (math.log(29.92) - log_pressure)
metres
# %% summary
{low: metres.quantile(0.05), middle: metres.quantile(0.5), high: metres.quantile(0.95)}
