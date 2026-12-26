# Asks what the data can say about causes, given a picture of what causes what.
#
#     use "cause"
#     let g = cause.graph("size -> treatment, size -> cured, treatment -> cured")
#     cause.adjustments(g, "treatment", "cured")                 # [["size"]]
#     let found = cause.effect(g, patients, "treatment", "cured")
#     found.estimate ± found.se
#     cause.e_value(found.ratio ?? 1)
#
# The picture is an assumption. Data can speak against it, which [check] looks
# for, and can never prove it, since several pictures imply the same data.
#
# In the text `a -> b` says that a is a cause of b. Arrows chain, `<-` points
# the other way, and `a <-> b` says that something unseen causes both. A comma
# or a new line starts another chain.

use "math"

## What causes what. [hidden] names what nobody measured.
type Graph = {
  nodes: str[],
  arrows: {from: str, to: str}[],
  hidden: str[],
}

## Reads a graph from text.
native fn graph(text: str, hidden: str[] = []) -> Graph

## The smallest sets of measured things that remove every path from the cause to
## the effect except the causal ones, smallest first and each in the order of the graph. An empty set in the list
## means that nothing needs adjusting for, and an empty list that no set of
## measured things is enough.
native fn adjustments(g: Graph, cause: str, effect: str) -> str[][]

## Whether adjusting for exactly these gives the effect.
native fn enough(g: Graph, cause: str, effect: str, given: str[]) -> bool

## What carries the effect and lets it be measured although something unseen
## causes both ends, or missing when nothing does.
native fn frontdoor(g: Graph, cause: str, effect: str) -> str[]?

## Whether the graph leaves [a] and [b] independent once [given] is known.
native fn separated(g: Graph, a: str, b: str, given: str[] = []) -> bool

## Two things that the graph says have nothing to do with each other once
## [given] is known.
type Independence = {
  a: str,
  b: str,
  given: str[],
}

## Every pair the graph leaves independent, each with the smallest sets that
## make it so. Only what was measured takes part.
native fn independences(g: Graph) -> Independence[]

## One independence beside the data. [cor] is the correlation that is left once
## [given] is taken out. [adjusted] is the p value after Holm's correction for
## all of the tests together, and the data speak [against] the graph when it is
## under 0.05.
type Checked = {
  a: str,
  b: str,
  given: str[],
  cor: num,
  p: num,
  adjusted: num,
  against: bool,
}

## Tests every independence that the graph implies. Only straight-line
## dependence shows, so passing is weak support and failing is strong evidence.
native fn check[D](g: Graph, data: D) -> Checked[]

## How much the cause changes the effect.
##
## [estimate] is the mean change when the cause goes from no to yes for
## everybody, or by 1 for a cause that is a number. For an effect that is yes or
## no it is a difference of chances, and [ratio] compares those chances.
## [overlap] is the smallest chance that anybody had of the group they were not
## in. [trouble] says what makes the answer doubtful.
type Effect = {
  estimate: num,
  se: num,
  low: num,
  high: num,
  p: num,
  ratio: num?,
  ratio_low: num?,
  ratio_high: num?,
  method: str,
  adjusted: str[],
  n: num,
  overlap: num?,
  trouble: str[],
}

native fn _effect[D](g: Graph, data: D, cause: str, effect: str, method: str, given: str[]?, level: num) -> Effect

## Estimates an effect, or stops when the graph says that the data cannot give
## it.
##
## "adjustment" models the outcome, "weighting" models who got the cause, and
## "robust" uses both and is right when either is. "frontdoor" goes through what
## carries the effect. Left out, it is "robust" for a cause of yes or no,
## "adjustment" for a number, and "frontdoor" when nothing else will do.
##
## [given] adjusts for a set of your own, which has to be [enough]. The models
## are linear in what they adjust for, or logistic for a yes or no.
fn effect[D](g: Graph, data: D, cause: str, effect: str, method: str in ["adjustment", "weighting", "robust", "frontdoor", "best"] = "best", given: str[]? = missing, level: num = 0.95) -> Effect {
  return _effect(g, data, cause, effect, method, given, level)
}

## How strong something unmeasured would have to be to explain a risk ratio
## away. It would need to be tied to both the cause and the effect by a risk
## ratio of at least [estimate], beyond everything adjusted for. [limit] is the
## same for the end of the interval nearer to 1, and is 1 when the interval
## already holds 1.
type EValue = {
  estimate: num,
  limit: num?,
}

fn _e(ratio: num) -> num {
  if not ratio > 0 {
    fail("a risk ratio is above 0, not ${ratio}")
  }
  let r = if ratio < 1 { 1 / ratio } else { ratio }
  return r + (r * (r - 1)) ** 0.5
}

## The E-value of a risk ratio, after VanderWeele and Ding.
fn e_value(ratio: num, low: num? = missing, high: num? = missing) -> EValue {
  if low == missing or high == missing {
    return {estimate: _e(ratio), limit: missing}
  }
  if low > ratio or high < ratio {
    fail("the interval from ${low} to ${high} does not hold ${ratio}")
  }
  let limit = if low <= 1 and high >= 1 { 1 } else if ratio > 1 { _e(low) } else { _e(high) }
  return {estimate: _e(ratio), limit: limit}
}

test "an e-value is that of the published example" {
  # VanderWeele and Ding, Annals of Internal Medicine 2017, on maternal
  # smoking and infant deaths, a risk ratio of 3.9 from 1.8 to 8.7.
  let e = e_value(3.9, low: 1.8, high: 8.7)
  assert e.estimate near 7.26 within 0.01
  assert e.limit ?? 0 near 3 within 0.01
  # A protective ratio is turned over first.
  assert e_value(1 / 3.9).estimate near e.estimate within 1e-9
  assert e_value(1.2, low: 0.9, high: 1.6).limit == 1
}

test "adjustment sets are those in the book" {
  # Pearl, Causality, 2nd edition, figure 3.4.
  let g = graph("x1 -> x3 -> xi -> x6 -> xj, x1 -> x4 -> xi, x2 -> x4 -> xj, x2 -> x5 -> xj")
  assert adjustments(g, "xi", "xj") == [["x1", "x4"], ["x3", "x4"], ["x4", "x2"], ["x4", "x5"]]
  assert not enough(g, "xi", "xj", ["x4"])
  assert not enough(g, "xi", "xj", ["x3", "x4", "x6"])
}

test "a common effect is left alone" {
  # The shape called M-bias. Adjusting for m would make a bias.
  let g = graph("u -> x, u -> m <- v, v -> y, x -> y", hidden: ["u", "v"])
  assert adjustments(g, "x", "y") == [[]]
  assert not enough(g, "x", "y", ["m"])
}

test "the front door is open when the back door is shut" {
  # Pearl, Causality, figure 3.5.
  let g = graph("smoking <-> cancer, smoking -> tar -> cancer")
  assert adjustments(g, "smoking", "cancer") == []
  assert frontdoor(g, "smoking", "cancer") == ["tar"]
  let bad = graph("smoking <-> cancer, smoking -> tar -> cancer, smoking <-> tar")
  assert frontdoor(bad, "smoking", "cancer") == missing
}

test "a graph says what is independent" {
  let g = graph("season -> rain -> wet, season -> sprinkler -> wet -> slippery")
  let found = independences(g).map(fn(i) => i.a + " " + i.b + " | " + i.given.join(" "))
  assert "rain sprinkler | season" in found
  assert "season wet | rain sprinkler" in found
  assert "season slippery | wet" in found
  assert separated(g, "season", "slippery", ["wet"])
  assert not separated(g, "rain", "sprinkler", ["season", "wet"])
}

# Two treatments for kidney stones, from Charig and others, BMJ 1986. Each is
# better on small and on large stones, or worse on both, and the totals say the
# opposite.
fn _stones() -> {open: bool[], large: bool[], cured: bool[]} {
  let out: {open: bool[], large: bool[], cured: bool[]} = {open: [], large: [], cured: []}
  let groups = [(true, false, 81, 87), (true, true, 192, 263), (false, false, 234, 270), (false, true, 55, 80)]
  for (open, large, cured, all) in groups {
    for i in range(all) {
      out.open.push(open)
      out.large.push(large)
      out.cured.push(i < cured)
    }
  }
  return out
}

test "every method agrees when the model has a term for everything" {
  let g = graph("large -> open, large -> cured, open -> cured")
  let data = _stones()
  # By hand: the chances in each group, weighted by 357 small and 343 large.
  let yes = (81 / 87 * 357 + 192 / 263 * 343) / 700
  let no = (234 / 270 * 357 + 55 / 80 * 343) / 700
  for method in ["adjustment", "weighting", "robust"] {
    let e = _effect(g, data, "open", "cured", method, missing, 0.95)
    assert e.estimate near yes - no within 1e-6
    assert e.ratio ?? 0 near yes / no within 1e-6
    assert e.adjusted == ["large"]
    # The binomial variance of the four groups and the spread of the two
    # differences over the sizes.
    if method != "robust" {
      assert e.se near 0.0335883 within 1e-6
    }
  }
}

test "an effect the data cannot give stops" {
  let g = graph("open <-> cured, open -> cured")
  assert fails {
    effect(g, _stones(), "open", "cured")
  }
}

fn _part(v: num) -> num {

  return v - floor(v)
}

# Sixty rows made up by a formula, so that another program can make them too.
fn _made() -> {age: num[], t: bool[], y: num[], ok: bool[], m: num[], z: num[]} {
  let out: {age: num[], t: bool[], y: num[], ok: bool[], m: num[], z: num[]} = {age: [], t: [], y: [], ok: [], m: [], z: []}
  for i in range(60) {
    let v = _part(i * 0.7548776662)
    let w = _part(i * 0.569840291)
    let age = round(4 * _part(i * 0.6180339887) - 2, 3)
    let t = v < 1 / (1 + math.exp(-0.8 * age))
    let one = if t { 1 } else { 0 }
    let m = round(0.7 * age + 2 * (v - 0.5), 3)
    out.age.push(age)
    out.t.push(t)
    out.y.push(round(1 + 2 * one + 1.5 * age + 0.5 * one * age + 3 * (w - 0.5), 3))
    out.ok.push(w < 1 / (1 + math.exp(-(0.3 + 0.9 * one + 0.6 * age))))
    out.m.push(m)
    out.z.push(round(1.2 * m + 0.4 * age + 2 * (w - 0.5), 3))
  }
  return out
}

test "estimates and errors match a system of estimating equations" {
  # From numpy, by solving the equations of each method together and taking the
  # sandwich variance of the solution. The "robust" errors there also count the
  # two models, which the usual formula here leaves out.
  let g = graph("age -> t, age -> y, t -> y, age -> ok, t -> ok")
  let want = [
    ("y", "adjustment", 2.0831110754, 0.2792894931),
    ("y", "weighting", 2.0106758769, 0.3384280382),
    ("y", "robust", 2.0198736416, 0.2866031632),
    ("ok", "adjustment", 0.175260975, 0.126636753),
    ("ok", "weighting", 0.1976264382, 0.1248853706),
    ("ok", "robust", 0.2024777318, 0.1275584044),
  ]
  for (on, method, value, se) in want {
    let e = _effect(g, _made(), "t", on, method, missing, 0.95)
    assert e.estimate near value within 1e-6
    assert e.se near se within if method == "robust" { 0.006 } else { 1e-6 }
    assert e.overlap ?? 0 near 0.2127113925 within 1e-6
  }
  let e = effect(g, _made(), "t", "ok", method: "weighting")
  assert e.ratio ?? 0 near 1.3477103983 within 1e-6
  assert e.ratio_low ?? 0 near 1.3477103983 * math.exp(-1.959963985 * 0.1976767412) within 1e-6
}

test "a number for a cause and a path through the front door" {
  let through = effect(graph("age <-> z, age -> m -> z"), _made(), "age", "z")
  assert (through.method, through.adjusted) == ("frontdoor", ["m"])
  assert through.estimate near 0.9291793296 within 1e-6
  assert through.se near 0.1217492085 within 1e-6
  let direct = effect(graph("age -> z, age -> m -> z"), _made(), "m", "z")
  assert (direct.method, direct.adjusted) == ("adjustment", ["age"])
  assert direct.estimate near 1.288960126 within 1e-6
  assert direct.se near 0.1276177603 within 1e-6
}

test "data that break an independence speak against the graph" {
  # scipy gives this correlation and p with m taken out of both.
  let found = check(graph("t -> m -> z"), _made())
  assert len(found) == 1
  assert found[0].cor near 0.4108545428 within 1e-6
  assert found[0].p near 0.0012278733 within 1e-8
  assert found[0].against
}

test "mistakes in a graph are told plainly" {
  assert fails {
    graph("a -> b -> a")
  }
  assert fails {
    graph("a - b")
  }
  assert fails {
    adjustments(graph("a -> b, c"), "a", "c")
  }
  assert fails {
    effect(graph("a -> b"), {a: [1, 2, 3], c: [1, 2, 3]}, "a", "b")
  }
}
