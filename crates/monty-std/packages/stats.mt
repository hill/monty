# Statistics: summaries, distributions, tests, models, survival, resampling
# and clusters.
#
#     use "stats"
#     let result = stats.t_test_two(treated, control)
#     print(result.p, result.effect.value, result.effect.low, result.effect.high)
#
#     let model = stats.ols("yield", plots, using: ["dose", "strain"])
#     for t in model.terms { print(t.name, t.estimate, t.p) }
#
# A test never answers with a bare p-value. It gives the statistic, the
# effect with its interval, and the p-value beside them. A p-value is an
# ordinary number. A belief about a proportion, a rate or a mean is a
# distribution, from the posterior functions.
#
# Data that a method has no answer for stops the program: a sample with no
# spread, a number that is not finite, a predictor that repeats another.

use "math"

## A quantity with its interval. [what] names it, as in "mean difference",
## "odds ratio" or "Cramer's V", and [level] is the confidence of the interval.
type Estimate = {
  what: str,
  value: num,
  low: num,
  high: num,
  level: num,
}

## The result of a test. [standard] is the effect without units, which is
## Cohen's d after a t-test and the rank-biserial correlation after a rank
## test. It is missing where the effect has no units to begin with.
type Test = {
  name: str,
  statistic: num,
  df: num?,
  p: num,
  effect: Estimate,
  standard: num?,
}

## One pair of groups after [anova], with the p-value and the interval
## widened for every pair being compared at once.
type Comparison = {
  a: str,
  b: str,
  p: num,
  effect: Estimate,
}

## A one-way analysis of variance. The effect is eta squared, the share of
## the variance between groups, and [omega_squared] corrects its upward bias.
type Anova = {
  statistic: num,
  df_between: num,
  df_within: num,
  p: num,
  effect: Estimate,
  omega_squared: num,
  pairs: Comparison[],
}

## One coefficient of a model, on the scale the model is linear in. That is
## the log odds for [logistic], the log rate for [poisson] and
## [negative_binomial], and the log hazard for [cox].
type Term = {
  name: str,
  estimate: num,
  se: num,
  statistic: num,
  p: num,
  low: num,
  high: num,
}

## A coefficient as a ratio, from [ratios].
type Ratio = {
  name: str,
  ratio: num,
  low: num,
  high: num,
  p: num,
}

## A predictor a model was fitted to. [levels] is empty for numbers. For
## strings its first entry is the level the others are compared with.
type Predictor = {
  name: str,
  levels: str[],
}

## What a model expects of new rows, from [predict], with one entry for each.
type Prediction = {
  value: Column[num],
  low: Column[num],
  high: Column[num],
}

## A linear model. [f] and [p] judge all of the predictors together and are
## missing when there are none.
##
## [autocorrelation] is how alike each residual is to the one in the row
## before. Far from 0, in rows that follow each other in time or space, it
## says the errors and intervals here are too small. Fit again with `lags`.
type LinearModel = {
  terms: Term[],
  n: num,
  df: num,
  sigma: num,
  r_squared: num,
  adjusted_r_squared: num,
  autocorrelation: num,
  f: num?,
  p: num?,
  log_likelihood: num,
  aic: num,
  fitted: Column[num],
  residuals: Column[num],
  predictors: Predictor[],
  covariance: num[][],
}

## A generalised linear model. [dispersion] is there for a negative binomial,
## whose variance is `mean + dispersion * mean * mean`, and is 0 when the
## counts spread no more than Poisson counts do.
type Model = {
  family: str,
  terms: Term[],
  n: num,
  df: num,
  deviance: num,
  null_deviance: num,
  log_likelihood: num,
  aic: num,
  dispersion: num?,
  fitted: Column[num],
  predictors: Predictor[],
  covariance: num[][],
}

## A proportional hazards model. [statistic] and [p] are its likelihood ratio
## test, and [concordance] is the share of comparable pairs whose order of
## events it gets right.
type CoxModel = {
  terms: Term[],
  n: num,
  events: num,
  log_likelihood: num,
  statistic: num,
  p: num,
  concordance: num,
  predictors: Predictor[],
  covariance: num[][],
  centre: num[],
}

## A survival curve, with one entry for each distinct time. [median] is
## missing when more than half are alive at the end.
type Survival = {
  time: num[],
  at_risk: num[],
  events: num[],
  censored: num[],
  survival: num[],
  low: num[],
  high: num[],
  median: num?,
}

## Rows sorted into groups. [labels] holds one number for each row, and
## [inertia] is the summed squared distance from each row to its centre.
type Clusters = {
  labels: num[],
  centres: num[][],
  inertia: num,
  iterations: num,
}

## Two clusters becoming one. A cluster below the number of rows is that row,
## and the merge at place i makes the cluster numbered rows + i.
type Merge = {
  a: num,
  b: num,
  height: num,
  size: num,
}

## A tree of merges. [order] is the rows in the order a dendrogram draws them.
type Tree = {
  merges: Merge[],
  order: num[],
}

## Principal components, strongest first. [scores] has a row for each row of
## the data and [loadings] a row for each of its columns, which [columns]
## names when the data had names.
type Components = {
  scores: num[][],
  loadings: num[][],
  variance: num[],
  explained: num[],
  centre: num[],
  scale: num[],
  columns: str[],
}

## A sample at a glance, from [describe].
type Summary = {
  n: num,
  mean: num,
  sd: num,
  min: num,
  q1: num,
  median: num,
  q3: num,
  max: num,
}

# ---- summaries ----------------------------------------------------------
#
# A sample is a num[] or a Column[num], here and in the tests below. What
# gives a value back for each one it was given answers in the same kind.

## The average.
native fn mean[X: nums](xs: X) -> num

## The middle value, or the average of the middle two.
native fn median[X: nums](xs: X) -> num

## The variance of a sample, over n - 1.
native fn variance[X: nums](xs: X) -> num

## The standard deviation of a sample, over n - 1.
native fn sd[X: nums](xs: X) -> num

## The value a share q of the way through the sorted sample, by the rule R
## and numpy use, which joins neighbours with a straight line.
native fn quantile[X: nums](xs: X, q: num) -> num

## Several quantiles for the price of one sort.
native fn quantiles[X: nums](xs: X, qs: num[]) -> num[]

## How far the sample leans to the right. A symmetric one gives 0.
native fn skew[X: nums](xs: X) -> num

## The weight of the tails, less the 3 of a normal.
native fn kurtosis[X: nums](xs: X) -> num

## The median distance from the median. The default scale makes it estimate
## the standard deviation of a normal sample. A scale of 1 leaves it raw.
native fn mad[X: nums](xs: X, scale: num = 1.4826022185056018) -> num

## Each value's place from 1 up, with ties sharing their average place.
native fn ranks[X: nums](xs: X) -> X

## The standard error of the mean.
native fn sem[X: nums](xs: X) -> num

## The interquartile range.
fn iqr[X: nums](xs: X) -> num {
  let q = quantiles(xs, [0.25, 0.75])
  return q[1] - q[0]
}

## How many standard deviations each value sits from the mean.
native fn zscores[X: nums](xs: X) -> X

## The size, centre, spread and quartiles of a sample.
native fn describe[X: nums](xs: X) -> Summary

## The correlation of two lists, by "pearson", "spearman" or "kendall".
native fn cor[X: nums, Y: nums](xs: X, ys: Y, method: str = "pearson") -> num

# ---- distributions ------------------------------------------------------
#
# The value is a number, or a column or a distribution of them, and the answer
# is the same kind of thing. The parameters are numbers.
#
# Each has a density or a probability, a cumulative chance and a quantile.
# Ask for the upper tail by name in place of taking 1 less the lower one,
# which has no digits left once the tail is small.
#
#     stats.normal_cdf(9, upper: true)

## The density at x of a normal distribution.
native fn normal_pdf[X: numeric](x: X, mean: num = 0, sd: num = 1) -> X

## The chance of a value up to x, or above it with `upper: true`.
native fn normal_cdf[X: numeric](x: X, mean: num = 0, sd: num = 1, upper: bool = false) -> X

## The value with a chance q of being at or below it.
native fn normal_quantile[X: numeric](q: X, mean: num = 0, sd: num = 1) -> X

## The density at x of Student's t with `df` degrees of freedom.
native fn t_pdf[X: numeric](x: X, df: num) -> X

## The chance of a value up to x, or above it with `upper: true`.
native fn t_cdf[X: numeric](x: X, df: num, upper: bool = false) -> X

## The value with a chance q of being at or below it.
native fn t_quantile[X: numeric](q: X, df: num) -> X

## The density at x of chi-squared with `df` degrees of freedom.
native fn chi_squared_pdf[X: numeric](x: X, df: num) -> X

## The chance of a value up to x, or above it with `upper: true`.
native fn chi_squared_cdf[X: numeric](x: X, df: num, upper: bool = false) -> X

## The value with a chance q of being at or below it.
native fn chi_squared_quantile[X: numeric](q: X, df: num) -> X

## The density at x of F with `df1` and `df2` degrees of freedom.
native fn f_pdf[X: numeric](x: X, df1: num, df2: num) -> X

## The chance of a value up to x, or above it with `upper: true`.
native fn f_cdf[X: numeric](x: X, df1: num, df2: num, upper: bool = false) -> X

## The value with a chance q of being at or below it.
native fn f_quantile[X: numeric](q: X, df1: num, df2: num) -> X

## The density at x of the beta distribution.
native fn beta_pdf[X: numeric](x: X, a: num, b: num) -> X

## The chance of a value up to x, or above it with `upper: true`.
native fn beta_cdf[X: numeric](x: X, a: num, b: num, upper: bool = false) -> X

## The value with a chance q of being at or below it.
native fn beta_quantile[X: numeric](q: X, a: num, b: num) -> X

## The density at x of the gamma distribution, whose mean is `shape / rate`.
native fn gamma_pdf[X: numeric](x: X, shape: num, rate: num = 1) -> X

## The chance of a value up to x, or above it with `upper: true`.
native fn gamma_cdf[X: numeric](x: X, shape: num, rate: num = 1, upper: bool = false) -> X

## The value with a chance q of being at or below it.
native fn gamma_quantile[X: numeric](q: X, shape: num, rate: num = 1) -> X

## The probability at k of the successes in `n` trials.
native fn binomial_pmf[X: numeric](k: X, n: num, chance: num) -> X

## The chance of a value up to k, or above it with `upper: true`.
native fn binomial_cdf[X: numeric](k: X, n: num, chance: num, upper: bool = false) -> X

## The smallest count with a chance q of being at or below it.
native fn binomial_quantile[X: numeric](q: X, n: num, chance: num) -> X

## The probability at k of a Poisson count.
native fn poisson_pmf[X: numeric](k: X, mean: num) -> X

## The chance of a value up to k, or above it with `upper: true`.
native fn poisson_cdf[X: numeric](k: X, mean: num, upper: bool = false) -> X

## The smallest count with a chance q of being at or below it.
native fn poisson_quantile[X: numeric](q: X, mean: num) -> X

## The probability at k of the failures before `size` successes. For a count with a given mean,
## `chance` is `size / (size + mean)`.
native fn negative_binomial_pmf[X: numeric](k: X, size: num, chance: num) -> X

## The chance of a value up to k, or above it with `upper: true`.
native fn negative_binomial_cdf[X: numeric](k: X, size: num, chance: num, upper: bool = false) -> X

## The smallest count with a chance q of being at or below it.
native fn negative_binomial_quantile[X: numeric](q: X, size: num, chance: num) -> X

## The probability at k of the successes among `draws` taken from `population` without
## replacement.
native fn hypergeometric_pmf[X: numeric](k: X, population: num, successes: num, draws: num) -> X

## The chance of a value up to k, or above it with `upper: true`.
native fn hypergeometric_cdf[X: numeric](k: X, population: num, successes: num, draws: num, upper: bool = false) -> X

## The smallest count with a chance q of being at or below it.
native fn hypergeometric_quantile[X: numeric](q: X, population: num, successes: num, draws: num) -> X

# ---- tests --------------------------------------------------------------
#
# Every p-value here is two-sided.

## Whether the mean of a sample is [mu].
native fn t_test[X: nums](xs: X, mu: num = 0, level: num = 0.95) -> Test

## Whether two groups have the same mean, by Welch's test. The effect is the
## mean of the first less the mean of the second. `pooled: true` asserts that
## the groups share one variance, which gives Student's test.
native fn t_test_two[A: nums, B: nums](a: A, b: B, pooled: bool = false, level: num = 0.95) -> Test

## Whether the mean difference within pairs is 0.
native fn t_test_paired[A: nums, B: nums](a: A, b: B, level: num = 0.95) -> Test

## Whether one group tends to hold larger values than another. The effect is
## the median difference between a member of each. The p-value is exact below
## 50 in each group with no ties, and a normal approximation otherwise.
native fn mann_whitney[A: nums, B: nums](a: A, b: B, level: num = 0.95) -> Test

## Whether a sample is centred on [mu], by the signed ranks. Values equal to
## [mu] are left out.
native fn wilcoxon[X: nums](xs: X, mu: num = 0, level: num = 0.95) -> Test

## Whether the differences within pairs are centred on 0.
native fn wilcoxon_paired[A: nums, B: nums](a: A, b: B, level: num = 0.95) -> Test

## Whether the rows and columns of a table of counts are independent.
## `yates: true` corrects a table of 2 by 2 towards the exact test.
native fn chi_squared_test(counts: num[][], yates: bool = false, level: num = 0.95) -> Test

## Whether counts follow expected proportions, which need not sum to 1.
native fn goodness_of_fit(observed: num[], expected: num[], level: num = 0.95) -> Test

## Whether the rows and columns of a table of 2 by 2 are independent, exactly.
## The odds ratio is the conditional estimate, as R gives it, and not the
## ratio of the cross products. With a zero in the table it is 0 or infinite.
native fn fisher_exact(counts: num[][], level: num = 0.95) -> Test

## Whether a proportion is [expected], exactly. See [posterior_proportion] for
## what the data says the proportion is.
native fn proportion_test(successes: num, trials: num, expected: num = 0.5, level: num = 0.95) -> Test

## Whether a sample of 3 to 5000 came from a normal distribution. W has no
## accepted interval, so the effect is the skewness.
native fn shapiro_wilk[X: nums](xs: X, level: num = 0.95) -> Test

## Whether a sample came from the distribution with this cdf. A cdf whose
## parameters were fitted to the same sample gives a p-value that is too
## large.
##
##     stats.ks_test(xs, fn(x: num) => stats.normal_cdf(x, 5, 2))
native fn ks_test[X: nums](xs: X, cdf: fn(num) -> num, level: num = 0.95) -> Test

## Whether two samples came from one distribution.
native fn ks_test_two[A: nums, B: nums](a: A, b: B, level: num = 0.95) -> Test

## Whether several groups have one mean, then Tukey's comparison of every
## pair. The groups come by name.
##
##     stats.anova({control: a, low: b, high: c})
native fn anova[G](groups: G, level: num = 0.95) -> Anova

## Whether several groups, given by name, sit at one place, by ranks.
native fn kruskal_wallis[G](groups: G, level: num = 0.95) -> Test

## Whether two lists are correlated, by "pearson", "spearman" or "kendall".
native fn cor_test[X: nums, Y: nums](xs: X, ys: Y, method: str = "pearson", level: num = 0.95) -> Test

# ---- many tests at once -------------------------------------------------

## P-values adjusted so that the chance of any false positive stays at the
## level they are compared with. [holm] promises the same and rejects more.
native fn bonferroni[P: nums](ps: P) -> P

## P-values adjusted as in [bonferroni], by Holm's step-down rule.
native fn holm[P: nums](ps: P) -> P

## P-values adjusted so that comparing them with 0.05 leaves an expected 5%
## of the discoveries false.
native fn benjamini_hochberg[P: nums](ps: P) -> P

# ---- models -------------------------------------------------------------
#
# Predictors come by name, in a record of lists or in a table. A list of
# bools counts as 0 and 1. A list of strings becomes a term for each level
# after the first in sorted order, named as in "strain[wt]".
#
# The outcome is a list, a column, or the name of a column in the same data.
# A model takes every other column as a predictor, or those in [using].
#
#     stats.ols("yield", plots)
#     stats.ols("yield", plots, using: ["dose", "strain"])

## A linear model by least squares.
##
## The usual errors hold when no row says anything about the next. Weekly
## readings of one thing do. `lags: 52` lets the errors of rows up to 52 apart
## be related, by Newey and West's method, which also allows for a spread that
## varies. The coefficients stay the same. Rows must be in order and evenly
## spaced, and the lags should reach as far as [autocorrelation] of the
## residuals does without passing a tenth or so of the rows.
native fn ols[Y, X](outcome: Y, predictors: X, using: str[] = [], intercept: bool = true, lags: num = 0, level: num = 0.95) -> LinearModel

## How alike a series is to itself [lag] steps later, from -1 to 1. Chance
## alone keeps it within about `2 / math.sqrt(len(xs))` of 0.
native fn autocorrelation[X: nums](xs: X, lag: num = 1) -> num

## The log odds of an outcome that is true or false. A predictor that
## separates the outcomes completely has no finite coefficient and stops the
## program.
native fn logistic[Y, X](outcome: Y, predictors: X, using: str[] = [], level: num = 0.95) -> Model

## The log rate of a count. [exposure] is how long or how much each count was
## taken over, such as hours watched or reads sequenced.
native fn poisson[Y, X](outcome: Y, predictors: X, using: str[] = [], exposure: num[] = [], level: num = 0.95) -> Model

## The log rate of a count that varies more than a Poisson count does, with
## the dispersion estimated from the data.
native fn negative_binomial[Y, X](outcome: Y, predictors: X, using: str[] = [], exposure: num[] = [], level: num = 0.95) -> Model

## What a fitted model expects at new values of its predictors, which come by
## name as they did for the fit. That is the mean for [ols], a chance for
## [logistic], a count for [poisson] and [negative_binomial], and for [cox]
## the hazard relative to an average subject. The interval is for that mean.
## `single: true` widens it to hold one new outcome, for [ols] alone.
##
##     stats.predict(model, {dose: [10, 20], strain: ["wt", "ko"]})
native fn predict[M, X](model: M, data: X, exposure: num[] = [], single: bool = false, level: num = 0.95) -> Prediction

## The coefficients of a model on a log scale as ratios, which are odds
## ratios for [logistic], rate ratios for the counts and hazard ratios for
## [cox].
fn ratios(terms: Term[]) -> Ratio[] {
  return terms.map(fn(t: Term) -> Ratio => {name: t.name, ratio: math.exp(t.estimate), low: math.exp(t.low), high: math.exp(t.high), p: t.p})
}

## The term of a model with this name.
fn term(terms: Term[], name: str) -> Term {
  for t in terms {
    if t.name == name {
      return t
    }
  }
  fail("no term is named '${name}', there are ${terms.map(fn(t: Term) => t.name).join(", ")}")
  return terms[0]
}

# ---- survival -----------------------------------------------------------
#
# `event` is true where the time ended in the event and false where the
# subject was last seen without it. Both are lists or columns.
#
#     stats.kaplan_meier(trial.months, trial.died)
#     stats.log_rank(trial.months, trial.died, trial.arm == "drug")

## The share still free of the event over time.
native fn kaplan_meier[T, E](time: T, event: E, level: num = 0.95) -> Survival

## Whether two groups survive alike. The effect is the hazard ratio of the
## treated to the rest.
native fn log_rank[T, E, G](time: T, event: E, treated: G, level: num = 0.95) -> Test

## How predictors scale the hazard, with Efron's handling of tied times. The
## time and the event may be names of columns, as an outcome may for [ols].
native fn cox[T, E, X](time: T, event: E, predictors: X, using: str[] = [], level: num = 0.95) -> CoxModel

# ---- resampling ---------------------------------------------------------

## An interval for any statistic of one sample, by the bias-corrected and
## accelerated bootstrap.
##
##     stats.bootstrap(xs, fn(v: num[]) => stats.median(v))
native fn bootstrap[X: nums](xs: X, statistic: fn(num[]) -> num, rounds: num = 2000, level: num = 0.95) -> Estimate

## Whether a statistic of two groups is larger than shuffling their members
## explains. The interval is the bootstrap's.
native fn permutation_test[A: nums, B: nums](a: A, b: B, statistic: fn(num[], num[]) -> num, rounds: num = 2000, level: num = 0.95) -> Test

# ---- posteriors ---------------------------------------------------------

## What is known about a proportion after some trials. The prior is a beta
## distribution, and its default of 1 and 1 holds every proportion equally
## likely.
##
##     let better = stats.posterior_proportion(18, 20) > stats.posterior_proportion(11, 20)
##     if better @ 0.95 { print("ship it") }
native fn posterior_proportion(successes: num, trials: num, prior_successes: num = 1, prior_failures: num = 1) -> Dist[num]

## What is known about a rate after counting events over an exposure, under
## Jeffreys's prior.
native fn posterior_rate(events: num, exposure: num = 1) -> Dist[num]

## What is known about the mean of a normal population after a sample, under
## the reference prior. Its central 95% is the interval [t_test] gives.
native fn posterior_mean[X: nums](xs: X) -> Dist[num]

# ---- clusters and components --------------------------------------------
#
# Rows are a list of lists, a `linalg.Matrix` or a table. [using] picks the
# columns of a table, which a table that also holds names needs.

## Sort rows into k groups around their means, from the best of several
## random starts. Groups are numbered by first appearance.
native fn kmeans[R](rows: R, k: num, starts: num = 10, using: str[] = []) -> Clusters

## Join the nearest clusters until one is left. The linkage is "average",
## "single", "complete" or "ward".
native fn hierarchical[R](rows: R, linkage: str = "average", using: str[] = []) -> Tree

## The group of each row when the tree is cut into k.
native fn cut(tree: Tree, k: num) -> num[]

## The directions the rows vary along most. `scaled: true` gives every column
## unit variance first, which columns in different units need.
native fn pca[R](rows: R, components: num? = missing, scaled: bool = false, using: str[] = []) -> Components

# ---- tests of this file -------------------------------------------------

let _a = [5.1, 4.9, 6.2, 5.8, 6, 5.5, 7.1, 6.6]
let _b = [4.1, 5, 4.4, 5.2, 3.9, 4.7, 5.3]

test "a summary describes a sample" {
  let s = describe([4, 1, 3, 2])
  assert s.n == 4
  assert s.mean == 2.5
  assert s.median == 2.5
  assert s.q1 == 1.75
  assert s.max == 4
  assert sd([2, 4, 4, 4, 5, 5, 7, 9]) near 2.138089935
  assert mad([1, 1, 2, 2, 4, 6, 9], scale: 1) == 1
  assert mean(zscores(_a)) near 0 within 0.000001
}

test "a quantile undoes a cdf" for q in [0.001, 0.2, 0.5, 0.99] {
  assert normal_cdf(normal_quantile(q)) near q
  assert t_cdf(t_quantile(q, 5), 5) near q
  assert gamma_cdf(gamma_quantile(q, 2, 3), 2, 3) near q
  assert beta_cdf(beta_quantile(q, 2, 3), 2, 3) near q
}

test "an upper tail keeps its digits" {
  assert normal_cdf(10, upper: true) > 0
  assert normal_cdf(10, upper: true) < 1e-22
  assert binomial_cdf(2, 5, 0.5) near 0.5
}

test "a test gives an effect with its interval" {
  let result = t_test_two(_a, _b)
  assert result.name == "Welch's two-sample t-test"
  assert result.p near 0.0026159014
  assert result.effect.value near mean(_a) - mean(_b)
  assert result.effect.low near 0.521584366
  assert result.effect.low < result.effect.value
}

test "rank tests agree on the direction" {
  let result = mann_whitney(_a, _b)
  assert result.statistic == 51
  assert result.standard ?? 0 > 0
}

test "groups come by name" {
  let result = anova({low: _a, high: _b, other: [5, 5.5, 6, 5.8]})
  assert len(result.pairs) == 3
  assert result.pairs[0].a == "low"
  assert result.pairs[0].b == "high"
}

test "adjusted p-values never shrink" {
  let ps = [0.01, 0.02, 0.03, 0.04]
  assert bonferroni(ps)[0] near 0.04
  assert holm(ps)[1] near 0.06
  assert benjamini_hochberg(ps)[0] near 0.04
}

test "a model labels its terms" {
  let model = ols([1, 2.5, 3.1, 4.4, 4.9, 6.2], {dose: [1, 2, 3, 4, 5, 6], strain: ["wt", "ko", "wt", "ko", "wt", "ko"]})
  assert model.terms.map(fn(t: Term) => t.name) == ["intercept", "dose", "strain[wt]"]
  assert term(model.terms, "dose").estimate near 0.95 within 0.1
  assert model.r_squared > 0.95
}

test "a table is a design" {
  let design = Table([
    {dose: 1, old: true}, {dose: 2, old: false}, {dose: 3, old: false}, {dose: 4, old: true}, {dose: 5, old: true},
  ])
  let model = ols([1.1, 2.3, 2.9, 4.2, 5.1], design)
  assert model.terms[2].name == "old"
}

type _Plot = {
  dose: num,
  strain: str,
  grown: num,
}

let _plots: Table[_Plot] = Table([
  {dose: 1, strain: "wt", grown: 1}, {dose: 2, strain: "ko", grown: 2.5}, {dose: 3, strain: "wt", grown: 3.1},
  {dose: 4, strain: "ko", grown: 4.4}, {dose: 5, strain: "wt", grown: 4.9}, {dose: 6, strain: "ko", grown: 6.2},
])

test "a column is a sample" {
  let doses = _plots.dose
  assert mean(doses) == 3.5
  assert describe(doses).median == 3.5
  assert t_test_two(doses, _plots.grown).p == t_test_two(doses.list(), _plots.grown.list()).p
  assert cor(doses, _plots.grown) > 0.99
  assert holm(Column([0.01, 0.04])).list() == holm([0.01, 0.04])
  assert zscores(doses).mean() near 0 within 0.000001
}

test "a model finds its columns by name" {
  let model = ols("grown", _plots)
  assert model.terms.map(fn(t: Term) => t.name) == ["intercept", "dose", "strain[wt]"]
  assert ols("grown", _plots, using: ["dose"]).terms.map(fn(t: Term) => t.name) == ["intercept", "dose"]
}

test "a prediction at the data is the fit" {
  let model = ols("grown", _plots)
  let again = predict(model, _plots)
  assert range(6).all(fn(i: num) => abs(again.value[i] - model.fitted[i]) < 1e-9)
  let one = predict(model, {dose: [7], strain: ["wt"]}, single: true)
  let mean = predict(model, {dose: [7], strain: ["wt"]})
  assert one.low[0] < mean.low[0]
}

test "rows that follow each other need lags" {
  let days = range(200)
  let wander = days.map(fn(d) => math.sin(d / 9))
  let y = Column(days) * 0.01 + Column(wander)
  let naive = ols(y, {day: days})
  let careful = ols(y, {day: days}, lags: 20)
  assert naive.autocorrelation > 0.9
  assert term(naive.terms, "day").estimate == term(careful.terms, "day").estimate
  assert term(careful.terms, "day").se > term(naive.terms, "day").se * 2
  assert autocorrelation(naive.residuals) near naive.autocorrelation
  assert autocorrelation([1, 2, 3, 4], 0) == 1
}

test "a distribution function takes a column" {
  let z = Column([-1, 0, 1])
  assert normal_cdf(z).list() == z.list().map(fn(x) => normal_cdf(x))
  assert normal_quantile(normal_cdf(z))[2] near 1
}

test "a new level has no prediction" {
  assert fails {
    predict(ols("grown", _plots), {dose: [7], strain: ["new"]})
  }
}

test "a table clusters by its columns" {
  let parts = kmeans(_plots, 2, using: ["dose", "grown"])
  assert parts.labels == [0, 0, 0, 1, 1, 1]
  assert pca(_plots, using: ["dose", "grown"]).columns == ["dose", "grown"]
}

test "study hours raise the odds of a pass" {
  let hours = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 1.75, 2, 2.25, 2.5, 2.75, 3, 3.25, 3.5, 4, 4.25, 4.5, 4.75, 5, 5.5]
  let passed = [0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1].map(fn(x: num) => x == 1)
  let model = logistic(passed, {hours: hours})
  assert model.terms[1].estimate near 1.5046454284
  assert ratios(model.terms)[1].ratio near 4.4816890703 within 0.1
}

test "a survival curve only falls" {
  let curve = kaplan_meier([1, 2, 3, 4, 5], [true, false, true, true, false])
  assert curve.survival[0] near 0.8
  assert curve.survival.pairs().all(fn(w: num[]) => w[1] <= w[0])
}

test "a posterior is a distribution" {
  let rate = posterior_proportion(18, 20)
  assert p(rate > 0.5) > 0.99
  assert (rate > 0.5) @ 0.95
}

test "a bootstrap brackets its statistic" {
  let found = bootstrap(_a, fn(v: num[]) => median(v))
  assert found.low <= found.value
  assert found.value <= found.high
}

test "clusters find the groups" {
  let rows = [[0, 0], [1, 0.2], [5, 5], [6, 5.5], [0.3, 1.1]]
  assert kmeans(rows, 2).labels == [0, 0, 1, 1, 0]
  assert cut(hierarchical(rows), 2) == [0, 0, 1, 1, 0]
  assert pca(rows).explained.sum() near 1
}

test "data with no answer is refused" for bad in [
  fn() { mean([]) },
  fn() { sd([1]) },
  fn() { t_test([2, 2, 2]) },
  fn() { cor([1, 1], [1, 2]) },
  fn() { ols([1, 2, 3, 4], {a: [1, 2, 3, 5], b: [2, 4, 6, 10]}) },
  fn() { normal_quantile(1.5) },
  fn() { benjamini_hochberg([1.2]) },
] {
  assert fails {
    bad()
  }
}
