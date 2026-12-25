# A robot arm runs a chunk of actions that a policy proposed. The chunk is
# checked against the arm's limits as whole columns before any of it is sent.

type Step = {t: num, shoulder: num, elbow: num, grip: num}

let limit = 1.5 # radians either side of centre
let top_speed = 2 # radians a second

## The stretch of a chunk that is safe to run, from its first step up to the
## first one that breaks a limit.
fn safe(plan: Table[Step]) -> Table[Step] {
  let inside = abs(plan.shoulder) <= limit and abs(plan.elbow) <= limit
  for i in range(len(plan)) {
    if not inside[i] {
      return plan.take(i)
    }
  }
  return plan
}

## The fastest a joint is asked to move between two neighbouring steps.
fn peak_speed(angle: Column[num], t: Column[num]) -> num {
  return abs((angle[1:] - angle[:-1]) / (t[1:] - t[:-1])).max() ?? 0
}

## Two overlapping chunks as one, the newer one trusted more at each step.
fn blend(old: Table[Step], new: Table[Step]) -> Table[Step] {
  let trust = Column(range(1, len(new) + 1)) / len(new)
  return new.with(
    shoulder: old.shoulder * (1 - trust) + new.shoulder * trust,
    elbow: old.elbow * (1 - trust) + new.elbow * trust,
  )
}

# A policy answers in the units it was trained on, so the training mean and
# spread turn its output back into radians.
let raw = json_text("{\"t\": [0, 0.1, 0.2, 0.3], \"shoulder\": [0, 0.5, 1, 4], \"elbow\": [0, -0.2, -0.4, -0.6], \"grip\": [1, 1, 0, 0]}")
let policy = raw as Table[Step]
let plan = policy.with(shoulder: policy.shoulder * 0.3 + 0.4)

print("proposed", plan.shoulder)
let ready = safe(plan)
print("safe steps", len(ready), "of", len(plan))
print("peak speed", peak_speed(ready.shoulder, ready.t))

test "a chunk stops at the first step outside the limits" {
  assert len(safe(plan)) == 3
}

test "the safe stretch keeps under the top speed" {
  assert peak_speed(ready.shoulder, ready.t) < top_speed
}

test "a blend ends on the newer chunk" {
  let old = plan.with(shoulder: plan.shoulder * 0)
  assert blend(old, plan).shoulder[3] == plan.shoulder[3]
}
