---
title: Statistics
summary: Tests that give an effect beside the p-value, models, and pictures of the data.
order: 6.5
---

The `stats` package provides the hypothesis tests and regression models that
you typically see in a published paper. Every test returns the effect size
together with a confidence interval alongside the p-value. That prevents you
from relying on a small p-value without knowing whether the actual difference
is large enough to matter.

## Look first

The example below uses the dried weights of plants grown under different
conditions, from Dobson's *An Introduction to Statistical Modelling* (1983). R
includes this dataset as `PlantGrowth`.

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

You can plot these groups with the `plot` package. Charts render directly in
the terminal, in a notebook, and in the playground, and `save` writes a chart
to an SVG file.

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

The p-value is just under 0.05, and the confidence interval explains why you
should interpret that result cautiously. The true difference could be close to
zero or nearly a full unit.

`mann_whitney`, `wilcoxon`, `fisher_exact`, `chi_squared_test`, and `cor_test`
all return the same `Test` type with an effect size and interval.

## More than two

If you test every pair of groups separately and keep the lowest p-value,
random noise can easily produce a false positive. Use `anova` to test all
groups together in a single comparison. Its pairwise results are already
adjusted for multiple testing.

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

When you run many tests at once, pass the resulting p-values to
`benjamini_hochberg`. That adjusts them to control the false discovery rate
(the expected proportion of significant results that are actually false).

```monty
use "stats"

print(stats.benjamini_hochberg([0.001, 0.02, 0.03, 0.5]))
```

```text
[0.004, 0.04, 0.04, 0.5]
```

## Fitting a line

A regression model takes an outcome column and a record or table of predictor
columns. In 1857, James Forbes studied whether you could use the boiling point
of water to estimate barometric pressure. Here are several of his published
measurements.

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

Monty automatically encodes text columns as indicator variables. Use
`logistic` for binary outcomes, and use `poisson` or `negative_binomial` for
count data. For survival analysis (where a study ends before every subject
experiences an event), use `kaplan_meier`, `log_rank`, or `cox`.

## An answer to decide with

A p-value does not directly tell you the probability that a hypothesis is
true. When you want to ask how likely a specific value or threshold is,
compute a posterior [distribution](/docs/distributions) instead.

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

When no built-in test matches your problem, use `bootstrap` or
`permutation_test` with a custom statistic function that you write yourself.
See the [package page](/packages/stats) for the full list of functions.
