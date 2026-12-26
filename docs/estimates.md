# Estimates

> This note was written for the first implementation, in Python. The `monty/*.py`
> files it names are in git at `f48cbb3`.

> Design note. Implemented.

> An estimate is a distribution that the author writes explicitly. Modelling
> it as `Dist[num]` directly reflects the author's stated uncertainty.

Monty refuses to fabricate a distribution from a detector score (DESIGN.md,
"It should not pretend confidence is probability"). An estimate is the opposite
case. When you write "the commute takes 20 to 40 minutes", you are stating a
belief distribution yourself, and the language takes you at your word.
Scientists and analysts often think in intervals while computing with means.
The `to` operator lets you write those intervals directly.

## Notation

```monty
let commute = 20 to 40
p(commute > 35)
mean(commute * 1.1)
```

`a to b` is an infix operator. Both operands must have type `num`, and the
result is `Dist[num]` carrying the source label `20 to 40`. Both the REPL and
the notebook display that estimate exactly as you wrote it.

The operator binds tighter than `~` and the comparison operators, and looser
than `+` and `-`. As a result, `1 to 10 * 2` parses as `1 to 20`, and
`d > 5 to 10` parses as `d > (5 to 10)`.

`to` does not chain: `1 to 2 to 3` is a parse error because a range of ranges
has no clear meaning.

`to` is a reserved keyword. Any existing program that uses `to` as a variable
name will fail to parse. That is a breaking change that release notes must
mention.

## Semantics

`a to b` defines a 90% interval: the 5th percentile of the distribution is `a`,
and the 95th percentile is `b`.

When `0 < a < b`, Monty constructs a lognormal distribution. Using `z = 1.6449`
(the 95th percentile of the standard normal distribution):

```text
mu    = (ln a + ln b) / 2
sigma = (ln b - ln a) / (2 z)
```

Otherwise the distribution is normal with the same interval.

```text
mu    = (a + b) / 2
sigma = (b - a) / (2 z)
```

If `a >= b`, Monty raises an error with the hint `10 to 100`.

Lognormal is the right default for positive bounds for two reasons. First, most
estimated quantities—durations, costs, cell counts on a slide—are
multiplicative and skew upward on the high side. Second, a lognormal
distribution never produces negative samples, ensuring that `20 to 40` minutes
cannot yield a negative commute time. Both Squiggle and Guesstimate chose
lognormal defaults, and their users rarely need to override them.

## Composition

Because an estimate is an ordinary `Dist[num]`, every distribution operation
works on it:

- Arithmetic lifts elementwise: `(20 to 40) + (5 to 10)` samples both operands
  and adds them.
- `p(d > x)` returns a probability, and `(d > x) @ 0.9` produces a checked
  boolean.
- `d | d > 30` conditions by rejection sampling just like any other
  distribution.
- Reusing a variable keeps samples correlated: `commute - commute` is exactly
  `0`, because one `Dist` value holds one fixed sample vector (`monty/dist.py`,
  the `Dist` class).

## Rules

1. An estimate SHOULD display as the author wrote it. Its label preserves the
   source text, and `hist`, `boxplot`, and `density` work on it without any
   special cases.
2. Monty SHOULD NOT present an estimate as a confidence interval computed from
   observed data. It represents a stated belief, and the operator's docstring
   says so explicitly.
3. `dur to dur` SHOULD wait. `Dist[dur]` does not yet support `mean`, `sd`, or
   `hist` (`monty/dist.py:195-198` rejects non-numeric samples). Until that
   support exists, `20s to 40s` remains a type error.
4. `to` SHOULD NOT chain or accept a third argument for a median. If skewed
   three-point intervals are ever needed, they belong in a separate
   constructor.

Measured against the DESIGN.md decision checklist, estimates are a general need
in media programs because almost every real-world measurement has a range. The
checker must know the result type (`Dist[num]`), and estimates compose cleanly
with all other distributions. Technically, a library function `estimate(20, 40)`
would work just as well, yet concise syntax is the whole point: the operator
lets authors write the interval that they mean.

## Proposed implementation

- `monty/lexer.py`: Add `to` to `KEYWORDS`.
- `monty/parser.py`: Insert a new `estimate` precedence level between
  `similarity` (line 228) and `additive` (line 235). Have `similarity` parse
  its operands with `estimate`. Raise "'to' does not chain" if a second `to`
  follows the first.
- `monty/format.py`: Add `to` to `PRECEDENCE` between `~` and `+`. The
  formatter raises `KeyError` on unknown operators (line 211), which makes this
  entry required for every example file.
- `monty/check.py`: In `Checker.binary` (line 401), dispatch `to` to a rule
  typing `num to num -> Dist[num]`. Reject other operand types with the hint
  `10 to 100`.
- `monty/dist.py`: Add `estimate(low, high)` beside `gauss` (line 54), calling
  `random.Random.lognormvariate` and `gauss`.
- `monty/interp.py`: In `binary` (line 114), handle `to` before falling
  through to arithmetic operators.
- `monty/lsp.py`: Add entries to `KEYWORDS` and `OPERATOR_DOCS`. Hover works
  automatically because `_word_at` already matches words.
- `editors/vscode/syntaxes/monty.tmLanguage.json`: Add a word operator pattern
  for `to`.
- Tests: `tests/test_dist.py` checks that the 5th and 95th sample quantiles of
  `10 to 100` fall near 10 and 100, that `-5 to 5` uses a normal distribution,
  that reversed bounds fail, and that the label round-trips.
  `tests/test_check.py` checks the result type and operand errors.
  `tests/test_format.py` verifies that `let e = 1 to 10 * 2` formats without
  parentheses while `(1 to 10) + 1` keeps them. `tests/test_lang.py` checks
  that `to` is reserved.
- `examples/tour.monty`: Add a stanza after `height` demonstrating
  `let commute = 20 to 40`.

## Sources

- [Squiggle, distribution creation](https://www.squiggle-language.com/docs/Guides/DistributionCreation).
  Provides the `5 to 10` notation: lognormal by default, normal when either
  bound is not positive.
- [Guesstimate](https://www.getguesstimate.com/) (Ozzie Gooen, 2015).
  Popularised 90% intervals as the basic unit of estimation in spreadsheets.
- Bornholt, Mytkowicz and McKinley,
  [Uncertain\<T\>: A First-Order Type for Uncertain Data](https://www.cs.utexas.edu/~bornholt/papers/uncertaint-asplos14.pdf)
  (ASPLOS 2014). Introduces the distribution type and conditional discipline
  that Monty already uses.
- Weinstein and Adam,
  [Guesstimation](https://press.princeton.edu/books/paperback/9780691129495/guesstimation)
  (Princeton University Press, 2008). Covers Fermi estimation in practice.
- Hubbard,
  [How to Measure Anything](https://www.howtomeasureanything.com/)
  (Wiley, 2007). Advocates calibrated 90% confidence intervals for expressing
  expert judgement.
