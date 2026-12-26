# Flu in a boarding school in 1978. Three hundred of 763 boys were in bed on the
# worst day. Every textbook fits one curve to that outbreak, and the curve looks
# right. Does the story behind it hold up?
#
# The counts are of boys in bed each day, read off a figure in the British
# Medical Journal, 4 March 1978, page 587, as given in De Vries and others, A
# Course in Mathematical Biology (2006), and in the R package `outbreaks`. The
# same report says that 512 boys fell ill. Avilov and others, J. R. Soc.
# Interface 21 (2024), 20240394, show at length why the textbook story fails.
# Run: monty run demos/elucidation/outbreak.mt

use "infer"
use "solve"

let boys = 763
let fell_ill = 512
let in_bed = [3, 8, 26, 76, 225, 298, 258, 233, 189, 128, 68, 29, 14, 4]

## How many boys can still catch it, pass it on, or lie in bed.
type School = {
  well: num,
  catching: num,
  bed: num,
}

## `spread` and `bed` are how fast it passes on and how fast a stage ends, each
## per day. `open` is the share of boys who could catch it at all, and `clump`
## is large when the counts vary no more than chance alone makes them.
type Textbook = {
  spread: num,
  bed: num,
  clump: num,
}
type Immune = {
  spread: num,
  bed: num,
  open: num,
  clump: num,
}
type Staged = {
  spread: num,
  catching: num,
  bed: num,
  open: num,
  clump: num,
}

let days = range(0, 15)

## The textbook story. A boy in bed is a boy who passes it on.
fn one_stage(spread: num, bed: num, open: num) -> School[] {
  let slope = fn(t: num, s: School) -> School {
    let caught = spread * s.well * s.bed / boys
    return {well: -caught, catching: 0, bed: caught - bed * s.bed}
  }
  return solve.ode(slope, {well: open * boys - 1, catching: 0, bed: 1}, days, rtol: 1e-4).states
}

## A boy passes it on while he is still up, and stops when he goes to bed.
fn two_stages(p: Staged) -> School[] {
  let slope = fn(t: num, s: School) -> School {
    let caught = p.spread * s.well * s.catching / boys
    let to_bed = p.catching * s.catching
    return {well: -caught, catching: caught - to_bed, bed: to_bed - p.bed * s.bed}
  }
  return solve.ode(slope, {well: p.open * boys - 1, catching: 1, bed: 0}, days, rtol: 1e-4).states
}

fn counted(states: School[], clump: num) -> Dist[num][] {
  return states[1:].map(fn(s) => infer.negative_binomial(max(s.bed, 0.001), clump))
}

## Everybody who had it by the end, out of all who could have had it.
fn ill(states: School[]) -> num {
  let first = states[0]
  return first.well + 1 - states[-1].well
}

## What one story makes of the outbreak.
type Verdict = {
  loo: infer.Loo,
  spread: Dist[num],
  ill: Dist[num],
}

let clump: Dist[num] = infer.exponential(10)

fn textbook() -> Verdict {
  let priors: Dist[Textbook] = {spread: 0.3 to 10, bed: 0.1 to 3, clump: clump}
  let states = fn(p: Textbook) => one_stage(p.spread, p.bed, 1)
  let found = infer.posterior(priors, fn(p: Textbook) => counted(states(p), p.clump), in_bed, target: 0.95)
  let p = infer.trusted(found)
  return {loo: infer.loo(found), spread: p.spread / p.bed, ill: p.map(fn(p) => ill(states(p)))}
}

fn immune() -> Verdict {
  let priors: Dist[Immune] = {spread: 0.3 to 10, bed: 0.1 to 3, open: infer.beta(2, 1), clump: clump}
  let states = fn(p: Immune) => one_stage(p.spread, p.bed, p.open)
  let found = infer.posterior(priors, fn(p: Immune) => counted(states(p), p.clump), in_bed, target: 0.95)
  let p = infer.trusted(found)
  return {loo: infer.loo(found), spread: p.spread * p.open / p.bed, ill: p.map(fn(p) => ill(states(p)))}
}

fn staged() -> Verdict {
  let priors: Dist[Staged] = {
    spread: 0.3 to 10,
    catching: 0.2 to 5,
    bed: 0.1 to 3,
    open: infer.beta(2, 1),
    clump: clump,
  }
  let found = infer.posterior(priors, fn(p: Staged) => counted(two_stages(p), p.clump), in_bed, target: 0.95)
  let p = infer.trusted(found)
  return {loo: infer.loo(found), spread: p.spread * p.open / p.catching, ill: p.map(fn(p) => ill(two_stages(p)))}
}

fn main() {
  let stories: Map[str, Verdict] = {textbook: textbook(), "some immune": immune(), "up, then in bed": staged()}
  print("the daily counts alone\n")
  let scores: Map[str, infer.Loo] = {}
  for name in stories.keys() {
    scores[name] = stories[name].loo
  }
  for r in infer.compare(scores) {
    print("  ${r.name.pad_end(16)} behind by ${round(r.behind, 1)} ± ${round(r.se, 1)}")
  }
  print("\nhow many boys each story says fell ill. The school counted ${fell_ill}\n")
  for name in stories.keys() {
    let v = stories[name]
    let sure = v.ill.interval(0.95)
    let r = v.spread.interval(0.95)
    print("  ${name.pad_end(16)} ${round(sure.low)} to ${round(sure.high)}, each boy infecting ${round(r.low, 1)} to ${round(r.high, 1)}")
  }
}

test "the curve cannot tell the stories apart and the total can" {
  let old = textbook()
  let new = staged()
  let ranked = infer.compare({old: old.loo, new: new.loo})
  assert not ranked[1].settled
  # The textbook has nearly every boy ill, and 512 of them were.
  assert (old.ill > 650) @ 0.95
  assert old.ill.interval(0.95).low > fell_ill
  let i = new.ill.interval(0.95)
  assert i.low < fell_ill and fell_ill < i.high
}
