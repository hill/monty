# near, the closeness operator

> Design note. Implemented for numbers, durations, colours and images.

> `~` measures how alike two things are. `near` judges whether they are
> close enough to act on. Only one of those questions has an honest
> default answer, and the language refuses to fake the other.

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

`~` returns a similarity score and verdicts come from ordinary
comparison, `a ~ b > 0.8`, so it needs no threshold syntax of its own.
`near` returns the verdict directly and carries a default tolerance,
with `within` to state one instead. The two were nearly merged and
SHOULD stay apart, for a reason worth recording. A `within` bound is a
distance, smaller is stricter. A similarity threshold is a floor,
larger is stricter. One clause serving both would silently reverse its
meaning with the operand type.

## Defaults, and who gets one

1. Numbers and durations are `near` when they differ by at most one
   part in a million of the larger value, with a floor of 1e-12 so
   comparisons against zero pass. Float representation error is a
   mathematical fact, so this default is honest.
2. `Dist` operands lift elementwise, so `d near 7 within 0.5` is
   evidence, `Dist[bool]`, and composes with `p()` and `@` like any
   other comparison on a distribution.
3. Sampled statistics deviate statistically, not by float error, so the
   default fails them on purpose. `mean(20 to 40)` sits about 1.2 from
   30 at 2000 samples, and `mean(commute) near 30 within 2` is the
   honest spelling. The tolerance is the author's claim about sampling
   noise, and the language SHOULD NOT invent it.
4. Strings are refused. `"cat" near "kitten"` errors with the hint
   `"cat" ~ "kitten" > 0.8`, because embedding cosines have no
   model-independent scale. Live numbers make the point, with the
   default CLIP text encoder `"cat" ~ "kitten"` is 0.855 and
   `"cat" ~ "spreadsheet"` is 0.635. Any built-in cutoff would be a
   claim about one model's geometry, which DESIGN.md forbids dressing
   up as a decision.
5. Colours have no default and `within` is required. Two renders of one
   chart differ by anti-aliasing, by quantisation and by a GPU's
   rounding, and none of those has a size the language can know. The
   distance is the largest difference across the four channels,
   Chebyshev rather than a perceptual metric, because the question the
   exact layer asks is whether the encoder wrote what the renderer
   meant, not whether a person would call two colours the same.
   `docs/pixels.md` has the argument.
6. Images compare the same way, pixel by pixel, and must share an
   extent. Different sizes is a failure rather than a `false`, because a
   program comparing an 800x600 render against a 1600x1200 one has a bug
   rather than a difference. A failed assertion prints how many pixels
   differ and the worst one, since two images print their filenames and
   a reader learns nothing from that.
7. Regions are reserved. `docs/proposals/spatial.md` designs `near` on two
   regions as a scale-relative gap rule combined with detection
   evidence, returning `Dist[bool]`. When that lands it lands on this
   operator, and the refusal message says so until then. Until it does,
   a region compares as the image view it is.

## Grammar

`near` sits at comparison precedence beside `in`, so
`people near bus @ 0.5` reads as `(people near bus) @ 0.5` and
`a + b near c * d` compares the sums. The `within` clause binds to its
`near` and takes a coalesce-level operand, so `x near y within t + 1`
puts the arithmetic inside the tolerance and `x near y within t and q`
puts the `and` outside the verdict. `within` is not an operator on its
own, `1 within 2` is a parse error. A chained `a near b near c` fails
in the checker, since a verdict is not a number. Both words are
reserved, a breaking change of the same shape `to` was.

A failed `assert a near b` prints both sides, exactly as `==` does,
which matters because the presentation rounds to six significant
figures and can print two unequal numbers identically.

## Sources

- [PEP 485, `math.isclose`](https://peps.python.org/pep-0485/), the
  relative-plus-floor tolerance shape
- [pytest.approx](https://docs.pytest.org/en/stable/reference/reference.html#pytest-approx),
  the testing default this follows
- [Julia `isapprox`](https://docs.julialang.org/en/v1/base/math/#Base.isapprox),
  approximate comparison as an operator (`≈`)
- [Goldberg, "What Every Computer Scientist Should Know About
  Floating-Point Arithmetic" (1991)](https://docs.oracle.com/cd/E19957-01/806-3568/ncg_goldberg.html)
- [Radford et al., "Learning Transferable Visual Models From Natural
  Language Supervision" (2021)](https://arxiv.org/abs/2103.00020), CLIP,
  whose embedding geometry is why cosine has no universal threshold
- [Playwright, `toHaveScreenshot`](https://playwright.dev/docs/api/class-locatorassertions#locator-assertions-to-have-screenshot-1),
  pixel tolerance as a number the test states, the shape the image case
  follows
- [Sharma, Wu and Dalal, "The CIEDE2000 color-difference formula"
  (2005)](https://doi.org/10.1002/col.20070), the perceptual metric the
  colour case declines to make a default
