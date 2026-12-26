---
title: Statistics
summary: Tests that give an effect beside the p-value, models, and pictures of the data.
order: 6.5
---

`use "stats"` has the tests and models a paper reports. Every test returns the
size of the effect with an interval, so a small p-value never travels alone.

## Look first

These are the dried weights of plants grown in different ways, from Dobson's *An
Introduction to Statistical Modelling* (1983). They ship with R as
`PlantGrowth`.

```monty
use "stats"

let control = [4.17, 5.58, 5.18, 6.11, 4.5, 4.61, 5.17, 4.53, 5.33, 5.14]
let treated = [6.31, 5.12, 5.54, 5.5, 5.37, 5.29, 4.92, 6.15, 5.8, 5.26]

print(stats.median(control), stats.median(treated))
print(round(stats.sd(control), 2), round(stats.sd(treated), 2))
```

```text
5.155 5.435
0.58 0.44
```

`plot` draws them. A chart shows in the terminal, a notebook and the
playground, and `save` writes it as an SVG file.

```monty
use "plot"

let control = [4.17, 5.58, 5.18, 6.11, 4.5, 4.61, 5.17, 4.53, 5.33, 5.14]
let treated = [6.31, 5.12, 5.54, 5.5, 5.37, 5.29, 4.92, 6.15, 5.8, 5.26]

plot.box({control: control, treated: treated}, y_label: "dried weight")
```

## Comparing two groups

```monty
use "stats"

let control = [4.17, 5.58, 5.18, 6.11, 4.5, 4.61, 5.17, 4.53, 5.33, 5.14]
let treated = [6.31, 5.12, 5.54, 5.5, 5.37, 5.29, 4.92, 6.15, 5.8, 5.26]
let t = stats.t_test_two(treated, control)

print(t.name)
print("p = ${round(t.p, 3)}")
print("${t.effect.what} ${round(t.effect.value, 2)}, from ${round(t.effect.low, 3)} to ${round(t.effect.high, 2)}")
```

```text
Welch's two-sample t-test
p = 0.048
mean difference 0.49, from 0.005 to 0.98
```

The p-value is just under 0.05, and the interval says why to be careful. The
true difference could be almost nothing or almost a whole unit.

`mann_whitney`, `wilcoxon`, `fisher_exact`, `chi_squared_test` and `cor_test`
answer with the same `Test`.

## More than two

Test every pair and keep the best p-value, and pure noise will give you a
finding. `anova` asks one question of all the groups, and its pairs are already
corrected.

```monty
use "stats"

let grown = stats.anova({
  control: [4.17, 5.58, 5.18, 6.11, 4.5, 4.61, 5.17, 4.53, 5.33, 5.14],
  first: [4.81, 4.17, 4.41, 3.59, 5.87, 3.83, 6.03, 4.89, 4.32, 4.69],
  second: [6.31, 5.12, 5.54, 5.5, 5.37, 5.29, 4.92, 6.15, 5.8, 5.26],
})
print("p = ${round(grown.p, 3)}")
for pair in grown.pairs {
  print(pair.a, "and", pair.b, round(pair.p, 3))
}
```

```text
p = 0.016
control and first 0.391
control and second 0.198
first and second 0.012
```

A program that runs thousands of tests passes the p-values through
`benjamini_hochberg`, which controls the share of findings that are false.

```monty
use "stats"

print(stats.benjamini_hochberg([0.001, 0.02, 0.03, 0.5]))
```

```text
[0.004, 0.04, 0.04, 0.5]
```

## Fitting a line

A model takes the outcome and a record or table of columns. James Forbes wanted
to know whether the temperature water boils at could stand in for a barometer.
These are some of the readings he published in 1857.

```monty
use "math"
use "stats"

let boils = [194.5, 197.9, 199.4, 200.9, 203.6, 209.5, 210.7, 212.2]
let pressure = [20.79, 22.4, 23.15, 23.89, 25.14, 28.49, 29.04, 30.06]

let fit = stats.ols(pressure.map(math.log), {boils: boils})
let slope = stats.term(fit.terms, "boils")
print("slope ${round(slope.estimate, 4)}, from ${round(slope.low, 4)} to ${round(slope.high, 4)}")

let camp = stats.predict(fit, {boils: [205]}, single: true)
print("at 205 F, ${round(math.exp(camp.value[0]), 1)} inches of mercury")
```

```text
slope 0.0206, from 0.0202 to 0.021
at 205 F, 25.9 inches of mercury
```

A column of text becomes a set of indicators. `logistic`, `poisson` and
`negative_binomial` fit yes-or-no outcomes and counts. `kaplan_meier`,
`log_rank` and `cox` handle a study that ended before everyone had an event.

## An answer to decide with

A p-value is an ordinary number. When the question is how likely something is,
ask for a posterior, which is a [distribution](/docs/distributions).

```monty
use "stats"

# 18 of 20 seeds came up. These numbers are made up.
let rate = stats.posterior_proportion(18, 20)

if (rate > 0.7) @ 0.9 {
  print("plant the lot")
} else {
  print("test more seeds")
}
```

```text
plant the lot
```

`bootstrap` and `permutation_test` take a statistic you write yourself, for the
question no named test asks. The [package page](/packages/stats) lists
everything.
