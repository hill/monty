# Which treatment for kidney stones is better? One cures more patients in all.
# The other cures more of those with small stones and more of those with large
# ones. The table cannot say which to believe, and a graph of causes can.
#
# The counts are from Charig and others, British Medical Journal 292 (1986),
# page 879, comparing open surgery with a puncture through the skin.
# Run: monty run demos/elucidation/stones.mt

use "cause"

type Patients = {
  surgery: bool[],
  large: bool[],
  cured: bool[],
}

fn patients() -> Patients {
  let out: Patients = {surgery: [], large: [], cured: []}
  let groups = [(true, false, 81, 87), (true, true, 192, 263), (false, false, 234, 270), (false, true, 55, 80)]
  for (surgery, large, cured, all) in groups {
    for i in range(all) {
      out.surgery.push(surgery)
      out.large.push(large)
      out.cured.push(i < cured)
    }
  }
  return out
}

## Doctors saw the size of the stone and chose. Size then stands behind both
## the choice and the cure.
fn size_first() -> cause.Graph => cause.graph("large -> surgery, large -> cured, surgery -> cured")

## Had the size been measured after the treatment, it would be part of what the
## treatment did, and the arrow would point the other way.
fn size_last() -> cause.Graph => cause.graph("surgery -> large, large -> cured, surgery -> cured")

fn points(x: num) -> str => "${round(100 * x, 1)} points"

fn told(e: cause.Effect) -> str {
  let by = if len(e.adjusted) == 0 { "nothing" } else { e.adjusted.join(", ") }
  return "${points(e.estimate)}, from ${points(e.low)} to ${points(e.high)}, adjusted for ${by}"
}

fn main() {
  let seen = patients()
  let first = cause.effect(size_first(), seen, "surgery", "cured")
  let last = cause.effect(size_last(), seen, "surgery", "cured")
  print("what surgery adds to the chance of a cure\n")
  print("  if size came first:  ${told(first)}")
  print("  if size came after:  ${told(last)}\n")
  print("The data are the same. Stones have a size before anybody treats them, so the")
  print("first graph is the one to use.\n")
  let better: Dist[num] = gauss(first.estimate, first.se)
  print("chance that surgery is better: ${round(p(better > 0), 2)}")
  let e = cause.e_value(first.ratio ?? 1, low: first.ratio_low, high: first.ratio_high)
  print("Something unmeasured, tied to both the choice and the cure by a ratio of only")
  print("${round(e.estimate, 2)}, would take the whole difference away.")
}

test "the answer turns over with the graph" {
  let seen = patients()
  let first = cause.effect(size_first(), seen, "surgery", "cured")
  let last = cause.effect(size_last(), seen, "surgery", "cured")
  assert first.adjusted == ["large"]
  assert last.adjusted == []
  # 273 of 350 against 289 of 350 in all.
  assert last.estimate near 273 / 350 - 289 / 350 within 1e-6
  assert first.estimate > 0 and last.estimate < 0
}

test "neither graph can be refuted by these data" {
  # Every pair is joined by an arrow, so neither graph implies an independence.
  assert cause.check(size_first(), patients()) == []
  assert cause.check(size_last(), patients()) == []
}

test "the size of the stone does not settle it for sure" {
  let e = cause.effect(size_first(), patients(), "surgery", "cured")
  assert e.low < 0 and e.high > 0
  assert cause.e_value(e.ratio ?? 1, low: e.ratio_low, high: e.ratio_high).limit == 1
}
