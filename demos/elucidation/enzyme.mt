# What puromycin does to an enzyme. The same enzyme was timed with the drug and
# without it. Does the drug make the enzyme faster, make it hold its substrate
# differently, both, or neither?
#
# The rates are Treloar's (1974), from Bates and Watts, Nonlinear Regression
# Analysis and Its Applications (1988), table A1.3. They are R's `Puromycin`.
# Run: monty run demos/elucidation/enzyme.mt

use "fit"
use "infer"

type Reading = {
  conc: num,
  rate: num,
  drug: bool,
}

## The top speed and the concentration that gives half of it, without the drug,
## and what the drug multiplies each of them by.
type Enzyme = {
  top: num,
  half: num,
  faster: num,
  looser: num,
}

type Noisy = {
  enzyme: Enzyme,
  noise: num,
}

fn readings() -> Reading[] {
  let conc = [0.02, 0.02, 0.06, 0.06, 0.11, 0.11, 0.22, 0.22, 0.56, 0.56, 1.1, 1.1]
  let treated = [76, 47, 97, 107, 123, 139, 159, 152, 191, 201, 207, 200]
  let untreated = [67, 51, 84, 86, 98, 115, 131, 124, 144, 158, 160]
  let with_drug = treated.zip(conc).map(fn(r) -> Reading => {conc: r[1], rate: r[0], drug: true})
  let without = untreated.zip(conc[0:11]).map(fn(r) -> Reading => {conc: r[1], rate: r[0], drug: false})
  return with_drug + without
}

fn speed(e: Enzyme, r: Reading) -> num {
  if r.drug {
    return e.top * e.faster * r.conc / (e.half * e.looser + r.conc)
  }
  return e.top * r.conc / (e.half + r.conc)
}

## One fit for each story. A story that leaves something alone holds it at 1.
fn stories(seen: Reading[]) -> Map[str, num] {
  let rates = seen.map(fn(r) => r.rate)
  let neither = fit.curve(
    fn(p: {top: num, half: num}, r: Reading) => speed({top: p.top, half: p.half, faster: 1, looser: 1}, r),
    seen, rates, {top: 180, half: 0.05},
  )
  let faster = fit.curve(
    fn(p: {top: num, half: num, faster: num}, r: Reading) => speed(
      {top: p.top, half: p.half, faster: p.faster, looser: 1}, r,
    ),
    seen, rates, {top: 180, half: 0.05, faster: 1},
  )
  let looser = fit.curve(
    fn(p: {top: num, half: num, looser: num}, r: Reading) => speed(
      {top: p.top, half: p.half, faster: 1, looser: p.looser}, r,
    ),
    seen, rates, {top: 180, half: 0.05, looser: 1},
  )
  let both = fit.curve(speed, seen, rates, {top: 180, half: 0.05, faster: 1, looser: 1})
  return {
    neither: fit.aicc(neither),
    "only faster": fit.aicc(faster),
    "only looser": fit.aicc(looser),
    both: fit.aicc(both),
  }
}

## What the drug does, with everything else left uncertain.
fn belief(seen: Reading[]) -> Dist[Noisy] {
  let priors: Dist[Noisy] = {
    enzyme: {top: 50 to 500, half: 0.01 to 1, faster: 0.3 to 3, looser: 0.3 to 3},
    noise: 1 to 50,
  }
  let model = fn(p: Noisy) => seen.map(fn(r) => gauss(speed(p.enzyme, r), p.noise))
  return infer.trusted(infer.posterior(priors, model, seen.map(fn(r) => r.rate)))
}

fn main() {
  let seen = readings()
  print("how well each story explains the rates, best first\n")
  for r in fit.compare(stories(seen)) {
    print("  ${r.name.pad_end(12)} weight ${round(r.weight, 3)}")
  }
  let e = belief(seen).enzyme
  let fast = e.faster.interval(0.95)
  let loose = e.looser.interval(0.95)
  print("\nwith the drug the enzyme is ${round(fast.low, 2)} to ${round(fast.high, 2)} times as fast")
  print("and needs ${round(loose.low, 2)} to ${round(loose.high, 2)} times the substrate to get going")
  print("chance that it is faster at all: ${round(p(e.faster > 1), 3)}")
  print("chance that it holds its substrate less well: ${round(p(e.looser > 1), 3)}")
}

test "the drug makes the enzyme faster" {
  let ranked = fit.compare(stories(readings()))
  assert ranked[0].name in ["only faster", "both"]
  # Either story in which it is no faster is out of the running.
  let slow = ranked.filter(fn(r) => r.name in ["neither", "only looser"])
  assert slow.all(fn(r) => r.weight < 0.01)
}

test "the untreated enzyme has the constants R finds" {
  # nls gives a top speed of 160.3 and a half point of 0.0477.
  let seen = readings().filter(fn(r) => not r.drug)
  let one = fit.curve(
    fn(p: {top: num, half: num}, r: Reading) => p.top * r.conc / (p.half + r.conc),
    seen, seen.map(fn(r) => r.rate), {top: 160, half: 0.05},
  )
  let found = fit.trusted(one)
  assert found.top near 160.3 within 0.1
  assert found.half near 0.0477 within 0.0001
}

test "faster is sure and looser is not" {
  let e = belief(readings()).enzyme
  assert (e.faster > 1.1) @ 0.95
  let loose = p(e.looser > 1)
  assert loose > 0.6 and loose < 0.999
}
