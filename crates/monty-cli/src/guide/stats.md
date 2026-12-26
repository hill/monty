# Statistics

Every test in `stats` returns its effect and an interval beside the p-value.

```monty
use "stats"

let control = [5.1, 4.9, 5.6, 5.2, 4.8, 5.3]
let treated = [5.9, 6.1, 5.7, 6.4, 6, 5.8]

test "two samples" {
  let result = stats.t_test_two(treated, control)
  assert result.p < 0.01
  assert result.effect.value near 0.833 within 0.001
  assert result.effect.low > 0
}

test "a summary" {
  let s = stats.describe(control)
  assert s.n == 6
  assert s.median near 5.15
}
```

`mean`, `sd`, `group_by`, `zip` and `shuffle` need no package.

```monty
test "lists of numbers" {
  assert mean(treated) > mean(control)
  assert control.sd() < 0.5
  let gaps = treated.zip(control).map(fn(pair) => pair[0] - pair[1])
  assert gaps.median() near 1 within 0.01
}
```

A model takes the outcome and a record or table of columns. A column of text becomes a set of indicators.

```monty
test "a line through some points" {
  let doses = Table([{dose: 1, y: 2.1}, {dose: 2, y: 3.9}, {dose: 3, y: 6.2}, {dose: 4, y: 7.8}])
  let model = stats.ols("y", doses)
  let slope = stats.term(model.terms, "dose")
  assert slope.estimate near 1.94
  assert slope.low < 2 and 2 < slope.high
  assert model.r_squared > 0.99
}
```

Rows that follow each other in time resemble each other, and the usual errors are then too small. `model.autocorrelation` far from 0 says so, and `lags` allows for it.

```monty
use "math"

test "a series needs lags" {
  let day = Column(range(200))
  let y = day * 0.01 + math.sin(day / 9)
  let naive = stats.ols(y, {day: day})
  let careful = stats.ols(y, {day: day}, lags: 20)
  assert naive.autocorrelation > 0.9
  assert stats.term(careful.terms, "day").se > stats.term(naive.terms, "day").se
}
```

An interval from `predict` trusts the shape of the model. Hold back the last rows and count how many it catches before believing it further out.

Many tests at once need a correction.

```monty
test "false discovery rate" {
  let adjusted = stats.benjamini_hochberg([0.001, 0.02, 0.03, 0.5])
  assert adjusted[0] near 0.004
}
```

Distributions come as `_pdf` or `_pmf`, `_cdf` and `_quantile`. Ask for the upper tail with `upper: true`, because `1 - cdf` loses the digits of a small one.

```monty
test "a tail" {
  assert stats.normal_quantile(0.975) near 1.96 within 0.001
  assert stats.normal_cdf(10, upper: true) > 0
}
```

`monty doc stats` lists the rest.
