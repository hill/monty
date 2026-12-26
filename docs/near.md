# near, the closeness operator

> Design note. Implemented for numbers, durations, colours and images.

> `~` measures how similar two values are. `near` decides whether they are
> close enough to accept. Only one of those questions has a principled default
> answer, and Monty refuses to invent a fake default for the other.

## The pair

```monty
"wireless headphones" ~ "bluetooth earbuds"   # -> num, the measure
img ~ "a golden retriever"                     # -> num

assert 0.1 + 0.2 near 0.3                      # -> bool, the verdict
assert mean(two) near 7 within 0.5             # stated tolerance
p(gauss(30, 5) near 30 within 1)               # lifts over Dist, like +
assert shot[50, 151] near colour("#1e1e2e") within 3
assert shot near image("golden.png") within 2  # every pixel, or a report
```

`~` returns a numeric similarity score. To turn that score into a decision, you
write an ordinary comparison such as `a ~ b > 0.8`. That keeps `~` free of any
special threshold syntax. By contrast, `near` returns a boolean verdict
directly using either a default tolerance or an explicit `within` clause.

We considered merging `~` and `near`, but they SHOULD stay separate. A
`within` bound measures distance, where smaller values are stricter. A
similarity threshold sets a minimum floor, where larger values are stricter. If
one clause served both operators, its direction would silently flip depending
on the operand type.

## Defaults, and who gets one

1. **Numbers and durations** qualify as `near` when they differ by at most one
   part in a million relative to the larger value, with a floor of 1e-12 so
   that comparisons against zero still succeed. Floating-point representation
   error is a well-defined mathematical fact, which justifies a default
   tolerance.
2. **`Dist` operands** lift elementwise. An expression such as
   `d near 7 within 0.5` evaluates to `Dist[bool]` and composes with `p()` and
   `@` just like any other distribution comparison.
3. **Sampled statistics** vary due to randomness rather than floating-point
   rounding, and the default tolerance intentionally fails them. For example,
   `mean(20 to 40)` lands roughly 1.2 away from 30 with 2,000 samples. Write
   `mean(commute) near 30 within 2` instead. The tolerance expresses your own
   claim about acceptable sampling noise, and Monty SHOULD NOT guess it for
   you.
4. **Strings are refused.** Writing `"cat" near "kitten"` raises an error with
   the hint `"cat" ~ "kitten" > 0.8`, because embedding cosine similarity has
   no scale that holds across models. Live numbers from the default CLIP text
   encoder illustrate the problem: `"cat" ~ "kitten"` scores 0.855, while
   `"cat" ~ "spreadsheet"` still scores 0.635. Any built-in cutoff would encode
   one model's embedding geometry, which DESIGN.md forbids presenting as a
   language decision.
5. **Colours require `within`.** Two renders of the same chart can differ
   because of anti-aliasing, quantisation, or GPU rounding, and Monty cannot
   know how large those differences should be. The distance metric is the
   largest difference across the four channels (Chebyshev distance) rather than
   a perceptual metric. In the exact layer, you are asking whether the encoder
   wrote what the renderer produced—not whether a human would judge two colours
   identical. See `docs/pixels.md` for the full argument.
6. **Images compare pixel by pixel** using the same channel distance, and both
   images must have the same dimensions. Comparing images of different sizes
   fails at run time instead of returning `false`, because comparing an 800×600
   render against a 1600×1200 render almost certainly indicates a bug rather
   than a visual difference. When an image assertion fails, Monty prints how
   many pixels differed and locates the worst mismatch. Simply printing two
   filenames would tell the reader nothing useful.
7. **Regions are reserved.** `docs/proposals/spatial.md` proposes defining
   `near` on two regions as a scale-relative gap rule combined with detection
   evidence, returning `Dist[bool]`. When that feature lands, it will use this
   operator; until then, the refusal message notes that reservation. Meanwhile,
   a region compares as its underlying image view.

## Grammar

`near` has comparison precedence alongside `in`. Thus `people near bus @ 0.5`
parses as `(people near bus) @ 0.5`, and `a + b near c * d` compares the
arithmetic results. The `within` clause attaches to `near` and accepts a
coalesce-level expression. That means `x near y within t + 1` includes `t + 1`
in the tolerance, whereas `x near y within t and q` leaves `and` outside the
comparison. `within` is not a standalone operator; `1 within 2` is a parse
error. Chaining `a near b near c` fails in the checker because a boolean
verdict cannot be compared as a number. Both `near` and `within` are reserved
keywords, a breaking change similar to reserving `to`.

When `assert a near b` fails, Monty prints both sides just as it does for
`==`. That output matters because display formatting rounds numbers to six
significant figures and can otherwise print two unequal numbers identically.

## Sources

- [PEP 485, `math.isclose`](https://peps.python.org/pep-0485/), defining the
  relative-plus-floor tolerance formula.
- [pytest.approx](https://docs.pytest.org/en/stable/reference/reference.html#pytest-approx),
  providing the testing default that Monty follows.
- [Julia `isapprox`](https://docs.julialang.org/en/v1/base/math/#Base.isapprox),
  offering approximate comparison as an operator (`≈`).
- [Goldberg, "What Every Computer Scientist Should Know About
  Floating-Point Arithmetic" (1991)](https://docs.oracle.com/cd/E19957-01/806-3568/ncg_goldberg.html).
- [Radford et al., "Learning Transferable Visual Models From Natural
  Language Supervision" (2021)](https://arxiv.org/abs/2103.00020), describing
  CLIP, whose embedding geometry explains why cosine similarity has no
  universal threshold.
- [Playwright, `toHaveScreenshot`](https://playwright.dev/docs/api/class-locatorassertions#locator-assertions-to-have-screenshot-1),
  expressing pixel tolerance as an explicit test parameter that matches
  Monty's image comparison.
- [Sharma, Wu and Dalal, "The CIEDE2000 color-difference formula"
  (2005)](https://doi.org/10.1002/col.20070), the perceptual metric that Monty
  declines to use as the default for colours.
