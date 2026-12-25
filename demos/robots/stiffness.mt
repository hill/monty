# A robot finger presses a gel to find how stiff it is. The motor and the load
# cell keep their own time, so the depths are lined up with the forces before
# a line is fitted, and the answer comes with its 95% interval.
# Run: monty run demos/robots/stiffness.mt

use "robot"
use "stats"

type Motor = {
  t: num[s],
  depth: num[mm],
}
type Cell = {
  t: num[s],
  force: num[N],
}
type Press = {
  depth: num[mm],
  force: num[N],
}

let speed: num[mm/s] = 2
let stiffness: num[N/mm] = 0.8

## Scatter that looks normal and comes out the same on every run.
fn scatter(i: num) -> num {
  return stats.normal_quantile((i + 1) * 0.618034 % 1)
}

# Synthetic logs. The finger touches the gel at 0.5 s, and the cell reads to
# about 0.05 N.
fn motor() -> Table[Motor] {
  let t = robot.ticks(100, 50 as num[1/s])
  return Table({t: t, depth: (t - 0.5 as num[s]) * speed})
}

fn cell() -> Table[Cell] {
  let t = robot.ticks(158, 80 as num[1/s])
  let noise = Column(range(158).map(scatter)) * 0.05 as num[N]
  let depth = ((t - 0.5 as num[s]) * speed).map(fn(d: num[mm]) => max(d, 0))
  return Table({t: t, force: depth * stiffness + noise})
}

## A row for each force, with the depth at that moment. The depth is the smooth
## one of the two. A line drawn between noisy forces would hide some of their
## scatter and make the interval too narrow.
fn line_up(m: Table[Motor], c: Table[Cell]) -> Table[Press] {
  return Table({depth: robot.resample(m.t, m.depth, c.t), force: c.force})
}

## Newtons per millimetre once the finger is in the gel.
fn fit(p: Table[Press]) -> stats.Term {
  let pressed = p[p.depth > 0]
  let model = stats.ols(pressed.force, pressed, using: ["depth"])
  return model.terms[1]
}

fn main() {
  let p = line_up(motor(), cell())
  print("synthetic press: ${len(p)} rows, ${p.depth.max()} mm deep, ${round(p.force.max() as num, 2)} N at most")
  let k = fit(p)
  print("stiffness ${round(k.estimate, 3)} N/mm, 95% interval ${round(k.low, 3)} to ${round(k.high, 3)}")
}

test "the interval holds the stiffness that made the data" {
  let k = fit(line_up(motor(), cell()))
  assert k.low < stiffness as num and stiffness as num < k.high
}

test "pairing the logs row by row gives the wrong answer" {
  let m = motor()
  let wrong = fit(Table({depth: m.depth, force: cell().force[:len(m)]}))
  assert wrong.high < stiffness as num
}
