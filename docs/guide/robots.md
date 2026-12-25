---
title: Robots
summary: Frames, sensor logs, LeRobot episodes and policies that answer late.
order: 9.5
---

`use "robot"` adds the parts of robot work that go wrong without an error.

## Frames and rotations

A frame's name is part of the type. This is where the tool sits in the base,
from the wrist in the base and the tool in the wrist.

```monty
use "robot"

let level = robot.from_xyzw("base", "wrist", 0, 0, 0.7071068, 0.7071068)
let wrist = robot.pose(level, {frame: "base", x: 1 as num[m], y: 0 as num[m], z: 0 as num[m]})
let grip = robot.pose(
  robot.from_wxyz("wrist", "tool", 1, 0, 0, 0),
  {frame: "wrist", x: 0.2 as num[m], y: 0 as num[m], z: 0 as num[m]},
)
let tool: robot.Pose["base", "tool"] = robot.chain(wrist, grip)
print(round(tool.x, 3), round(tool.y, 3), round(tool.z, 3))
```

```text
1 0.2 0
```

The names say which order a quaternion was stored in, so there is no `wxyz`
or `xyzw` to remember later. Chaining two poses whose middle frames differ is
an error.

```monty-error
use "robot"

let wrist = robot.from_wxyz("base", "wrist", 1, 0, 0, 0)
let camera = robot.from_wxyz("camera", "tool", 1, 0, 0, 0)
robot.then(wrist, camera)
```

```text
error (line 5, col 19): argument wants {from: "tool", into: "wrist", qw: num, qx: num, qy: num, qz: num}, got {from: "tool", into: "camera", qw: num, qx: num, qy: num, qz: num}
```

## Sensors that never tick together

`nearest` finds the row of one log that goes with each row of another, and
stops the program when there is none close enough.

```monty
use "robot"

type Frame = {t: num[s], file: str}

let frames: Table[Frame] = Table({t: [0, 0.033, 0.067], file: ["a", "b", "c"]})
let joints: Table[{t: num[s], elbow: num[rad]}] = Table({t: [0.01, 0.03, 0.06], elbow: [1, 2, 3]})
let seen = frames[robot.nearest(frames.t, joints.t, 0.02 as num[s])]
print(joints.with(file: seen.file))
```

```text
Table{t: [0.01, 0.03, 0.06], elbow: [1, 2, 3], file: ["a", "b", "c"]}
```

`resample` draws a straight line between readings instead.

## LeRobot episodes

`robot.columns(root)` lists the names in a LeRobot v3 dataset on this
machine. Pick the ones you want in a type, and give each its unit.

```monty
use "robot"

type Step = {
  timestamp: num[s],
  action_elbow_pos: num[deg],
  observation_state_elbow_pos: num[deg],
}

fn lag(root: str) -> num[deg] {
  let log = robot.episode(root, 0) as Table[Step]
  return abs(log.action_elbow_pos - log.observation_state_elbow_pos).mean()
}
```

The dataset does not record units, so find out what they are before you
write them. LeRobot's SO arms can store a joint in degrees or as a share of
its travel from -100 to 100. A smallest or largest value of exactly 100 in
the statistics means the second. `robot.dataset_stats(root)` has its training statistics under
the same names. Reading a dataset needs pyarrow.

`frames` gives what a camera saw, one image for each row of the episode. It
needs ffmpeg.

```monty
use "robot"

fn first_look(root: str) -> Image {
  return robot.frames(root, 0, robot.cameras(root)[0], every: 10)[0]
}
```

## The scale a policy was trained in

A policy answers in the scale of its training data. `standardise` and
`squeeze` take the unit off on the way in, and `unstandardise` and `unsqueeze`
put it back, so a raw answer cannot pass for an angle.

```monty
use "robot"

let seen: Column[num[deg]] = Column([10, 20, 30])
let scale = robot.stats(seen)
let answer = Column([0, 1])
let angle: Column[num[deg]] = robot.unstandardise(answer, scale)
print(angle)
```

```text
Column[20, 28.165]
```

## A policy that answers late

A learned policy returns a chunk of actions, and the arm keeps moving while it
thinks. `rehearse` runs one against a pretend clock and counts the ticks with
nothing to do.

```monty
use "robot"

type Step = {x: num}

fn starved(ask_at: num) -> num {
  let report = robot.rehearse(
    300,
    {rate: 30 as num[1/s], ask_at: ask_at, deadline: 1 as num[s]},
    fn(call: num) => 0.2 as num[s],
    fn(tick: num) => tick,
    fn(tick: num) => Table({x: range(tick, tick + 20)}),
    fn(old: Step, new: Step) => new,
    fn(step: Step?) {
    },
  )
  return report.starved
}

print(starved(0), starved(6))
```

```text
90 6
```

## Asking an openpi server

`openpi` connects to a policy server and `ask` sends it one observation. The
server does not name its actions, so you do, in the order of the robot the
policy was trained on.

```monty
use "robot"

type Step = {shoulder: num[rad], elbow: num[rad], gripper: num}

fn next(p: robot.Policy, state: Column[num[rad]], shot: Image) -> Table[Step]? {
  let seen = {"observation/state": state, "observation/image": shot, prompt: "lift the cup"}
  let answer = robot.ask(p, seen, deadline: 0.5 as num[s])
  if answer == missing {
    return missing
  }
  return answer.steps as Table[Step]
}

fn start(url: str) -> robot.Policy {
  return robot.openpi(url, ["shoulder", "elbow", "gripper"])
}
```

An answer that comes after the deadline is `missing`, and the checker makes
you say what the robot does then. A reply with the wrong number of joints, or
with a number that is not finite, stops the program.

The names in an observation come from the policy's training config. A server
compiles its model on the first call, so give that one a minute or two. This
needs msgpack.

`ask` returns numbers and moves nothing.

## Moving while the policy thinks

`drive` takes the same plan as `rehearse` and runs it on the real clock. The
question goes out in the background and the steps already in hand carry on.

```monty
use "robot"

type Step = {elbow: num[rad]}

fn run(p: robot.Policy, look: fn(num) -> {state: num[]}, send: fn(Step?) -> nil) -> robot.Drive {
  return robot.drive(
    300,
    {rate: 30 as num[1/s], ask_at: 8, deadline: 0.5 as num[s]},
    p,
    look,
    fn(raw: Json) => raw as Table[Step],
    fn(old: Step, new: Step) => new,
    send,
  )
}
```

`send` is yours, and it is the only thing here that can move a robot. It gets
`missing` when there is no step to run, and has to hold the robot still. Check
each step against the joint limits there too.

`drive` returns how long every answer took. Give those times to `rehearse` to
try another plan with nothing connected.
