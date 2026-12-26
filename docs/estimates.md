# Estimates

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented.

> An estimate is a distribution the author states, so `Dist[num]` is honest
> for it.

Monty refuses to manufacture a distribution from a detector score
(DESIGN.md, "It should not pretend confidence is probability"). An estimate
is the opposite case. When you write "the commute takes 20 to 40 minutes" you
are stating a distribution, and the language should take you at your word.
Scientists and analysts think in intervals and write means. The notation
below lets them write the interval.

## Notation

```monty
let commute = 20 to 40
p(commute > 35)
mean(commute * 1.1)
```

`a to b` is an infix operator. Both sides are `num` and the result is
`Dist[num]` with the label `20 to 40`, so the REPL and the notebook show the
estimate as written.

The operator binds tighter than `~` and the comparisons and looser than `+`
and `-`. So `1 to 10 * 2` is `1 to 20` and `d > 5 to 10` is `d > (5 to 10)`.

It does not chain. `1 to 2 to 3` is a parse error, because a range of ranges
has no meaning.

`to` becomes a reserved word. Any program that uses `to` as a variable name
stops parsing. That is a breaking change and the release note must say so.

## Semantics

`a to b` is a 90% interval. The 5th percentile of the distribution is `a`
and the 95th percentile is `b`.

When `0 < a < b` the distribution is lognormal. With `z = 1.6449` (the 95th
percentile of the standard normal),

```text
mu    = (ln a + ln b) / 2
sigma = (ln b - ln a) / (2 z)
```

Otherwise the distribution is normal with the same interval.

```text
mu    = (a + b) / 2
sigma = (b - a) / (2 z)
```

`a >= b` is an error with the hint `10 to 100`.

Lognormal is the right default for two reasons. Most estimated quantities
are multiplicative. A duration, a cost, a count of cells on a slide, all
spread out more on the high side. A lognormal also never samples a negative
number, so `20 to 40` minutes never produces a negative commute. Squiggle
and Guesstimate made the same choice and their users rarely override it.

## Composition

An estimate is an ordinary `Dist[num]`, so everything that works on a
distribution works on it.

- Arithmetic lifts. `(20 to 40) + (5 to 10)` samples both and adds.
- `p(d > x)` gives a probability and `(d > x) @ 0.9` gives a checked bool.
- `d | d > 30` conditions by rejection like any other distribution.
- Reuse stays correlated. `commute - commute` is exactly 0, because one
  `Dist` object is one sample vector (`monty/dist.py`, the `Dist` class).

## Rules

1. An estimate SHOULD read as the author wrote it. The label is the source
   text, and `hist`, `boxplot` and `density` work on it unchanged.
2. The language SHOULD NOT present an estimate as a confidence interval
   computed from data. It is a statement of belief, and the doc string of
   the operator says so.
3. `dur to dur` SHOULD wait. `Dist[dur]` has no `mean`, `sd` or `hist`
   support today (`monty/dist.py:195-198` rejects non-numeric samples), so
   `20s to 40s` is a type error until that lands.
4. `to` SHOULD NOT chain or take a third argument for the median. A skewed
   interval is a different constructor, if it is ever needed.

Against the DESIGN.md decision checklist, the operator is a general property
of media programs (every measurement has a range), the checker must know the
result type, and the result composes with every other distribution. A
library function `estimate(20, 40)` would lose nothing technically, but
notation is the point. The operator exists so that people write the interval
they mean.

## Proposed implementation

- `monty/lexer.py`. Add `to` to `KEYWORDS`.
- `monty/parser.py`. A new `estimate` level between `similarity` (line 228)
  and `additive` (line 235). `similarity` calls `estimate` for its operands.
  A second `to` after the first raises "'to' does not chain".
- `monty/format.py`. Add `to` to `PRECEDENCE` between `~` and `+`. The
  formatter raises `KeyError` for an unknown operator (line 211), so every
  example file depends on this entry.
- `monty/check.py`. `Checker.binary` (line 401) dispatches `to` to a new
  rule, `num to num -> Dist[num]`, any other operand types error with the
  hint `10 to 100`.
- `monty/dist.py`. `estimate(low, high)` beside `gauss` (line 54), using
  `random.Random.lognormvariate` and `gauss`.
- `monty/interp.py`. `binary` (line 114) evaluates `to` before the
  arithmetic fall-through.
- `monty/lsp.py`. `KEYWORDS` and `OPERATOR_DOCS` entries. `_word_at` already
  matches a word, so hover works.
- `editors/vscode/syntaxes/monty.tmLanguage.json`. A word operator pattern.
- Tests. `tests/test_dist.py` checks the 5th and 95th sample quantiles of
  `10 to 100` land near 10 and 100, that `-5 to 5` is normal, that reversed
  bounds error, and that the label round-trips. `tests/test_check.py` checks
  the result type and the operand error. `tests/test_format.py` checks
  `let e = 1 to 10 * 2` formats without parentheses and `(1 to 10) + 1`
  keeps them. `tests/test_lang.py` checks `to` is reserved.
- `examples/tour.monty`. A stanza after `height` with `let commute = 20 to
  40`.

## Sources

- [Squiggle, distribution creation](https://www.squiggle-language.com/docs/Guides/DistributionCreation).
  The `5 to 10` notation, lognormal by default, normal when a bound is not
  positive.
- [Guesstimate](https://www.getguesstimate.com/) (Ozzie Gooen, 2015). The
  spreadsheet that made 90% intervals the unit of estimation.
- Bornholt, Mytkowicz and McKinley,
  [Uncertain\<T\>: A First-Order Type for Uncertain Data](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
  (ASPLOS 2014). The distribution type and the conditional discipline that
  monty already uses.
- Weinstein and Adam,
  [Guesstimation](https://press.princeton.edu/books/paperback/9780691129495/guesstimation)
  (Princeton University Press, 2008). Fermi estimation as a practice.
- Hubbard,
  [How to Measure Anything](https://www.howtomeasureanything.com/)
  (Wiley, 2007). Calibrated 90% confidence intervals as the way experts
  state what they know.
