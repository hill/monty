# A policy that thinks for longer than its plan lasts leaves the arm with
# nothing to do. A rehearsal needs no robot, and finds the cure for hiccups.
# Run: monty run demos/robots/slow_policy.mt

use "robot"

type Step = {
  lift: num[mm],
}
## 20 ticks a second. Ask again with 4 steps left, and give up after 0.5 s.
let plan: robot.Schedule = {rate: 20 as num[1/s], ask_at: 4, deadline: 0.5 as num[s]}

let brisk: robot.Schedule = {...plan, deadline: 0.2 as num[s]}

type Outcome = {
  report: robot.Report,
  worst: num[mm],
}

## Where the arm should be, on a steady climb of 2 mm a tick.
fn wanted(tick: num) -> num[mm] {
  return 2 * tick as num[mm]
}

## A synthetic policy. It sees the tick and answers with the next 10 steps.
fn policy(tick: num) -> Table[Step] {
  return Table(range(10).map(fn(i: num) -> Step => {lift: wanted(tick + i)}))
}

## Ten seconds of climbing, and the furthest the arm fell behind.
fn climb(latency: fn(num) -> num[s], plan: robot.Schedule = plan) -> Outcome {
  let at: num[mm] = 0
  let worst: num[mm] = 0
  let tick = 0
  let report = robot.rehearse(
    200,
    plan,
    latency,
    fn(tick: num) => tick,
    policy,
    fn(old: Step, new: Step) => new,
    fn(s: Step?) {
      at = if s == missing { at } else { s.lift }
      worst = max(worst, wanted(tick) - at)
      tick = tick + 1
    },
  )
  return {report: report, worst: worst}
}

## Every fifth answer takes far longer than the rest.
fn hiccups(call: num) -> num[s] {
  return if call % 5 == 4 { 0.6 as num[s] } else { 0.1 as num[s] }
}

fn show(name: str, o: Outcome) {
  print("${name}: held for ${o.report.starved} ticks, ${o.report.late} late, up to ${o.worst} mm behind")
}

fn main() {
  for ms in [50, 200, 300, 450] {
    show("${ms} ms", climb(fn(call: num) => (ms / 1000) as num[s]))
  }
  show("hiccups", climb(hiccups))
  show("hiccups, given up on sooner", climb(hiccups, brisk))
}

test "an answer that beats the last step costs only the first wait" {
  assert climb(fn(call: num) => 0.2 as num[s]).report.starved == 4
}

test "a slower policy never does better" {
  let held = [50, 200, 300, 450].map(fn(ms: num) => climb(fn(call: num) => (ms / 1000) as num[s]).report.starved)
  assert held == held.sort()
}

test "giving up sooner on a stuck call keeps the arm closer" {
  assert climb(hiccups, brisk).worst < climb(hiccups).worst
}
