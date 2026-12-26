---
title: Robots
summary: Frames, sensor logs, LeRobot episodes and policies that answer late.
order: 9.5
---

The `robot` package adds type safety and timing helpers for robotics code,
catching common mistakes—such as mismatched coordinate frames, unscaled policy
outputs, and late actions—that would otherwise fail silently.

## Frames and rotations

Coordinate frame names are tracked directly in the type. The example below
computes the tool pose relative to the base frame by chaining the wrist pose
(in `base`) with the tool pose (in `wrist`).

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

The constructor names (`from_wxyz` and `from_xyzw`) state the quaternion
component order explicitly. That eliminates ambiguity when loading rotations
from different libraries. If you try to chain two poses or rotations whose
intermediate frames do not match, the type checker reports an error.

```monty-error
use "robot"

let wrist = robot.from_wxyz("base", "wrist", 1, 0, 0, 0)
let camera = robot.from_wxyz("camera", "tool", 1, 0, 0, 0)
robot.then(wrist, camera)
```

```text
error (line 5, col 19): argument wants robot.Rotation["wrist", ?], got robot.Rotation["camera", "tool"]
```

## Sensors that never tick together

Sensors rarely publish readings on the exact same timestamps. `robot.nearest`
matches each timestamp in one log to the closest timestamp in another and
stops with an error if no reading falls within the allowed tolerance.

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

Use `robot.resample` instead when you want linear interpolation between
readings.

## LeRobot episodes

`robot.columns(root)` lists the column names in a local LeRobot v3 dataset.
Define a record type containing the columns that you need and attach the
appropriate physical unit to each one.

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

Because LeRobot datasets do not store units in their metadata, verify the
conventions for your robot before annotating your type. For example,
LeRobot's SO arms store joint positions either in degrees or as a normalised
range from -100 to 100. If the minimum or maximum in the dataset statistics
is exactly 100, the values use the normalised range. Call
`robot.dataset_stats(root)` to inspect those training statistics under the
same column names.

Use `robot.frames` to extract camera images aligned to the rows of an episode.
This requires ffmpeg.

```monty
use "robot"

fn first_look(root: str) -> Image {
  return robot.frames(root, 0, robot.cameras(root)[0], every: 10)[0]
}
```

## The scale a policy was trained in

A learned policy outputs normalised numbers in the scale of its training data.
`standardise` and `squeeze` strip the physical unit when preparing inputs, and
`unstandardise` and `unsqueeze` restore the unit on the way out. That prevents
your code from accidentally sending a raw normalised number as a joint angle.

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

Learned policies typically return a chunk of future actions while the robot
continues executing earlier steps during inference. `robot.rehearse` simulates
that loop against a virtual clock and counts how many control ticks run out
of actions (starvation ticks). This helps you tune `ask_at` and latency
budgets before connecting real hardware.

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

`robot.openpi` connects to an openpi policy server, and `robot.ask` sends a
single observation to it. Because the server returns unnamed action vectors,
you supply the action names in the order that the policy was trained on.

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

If a response arrives after the deadline, `robot.ask` returns `missing`, and
the type checker forces you to handle that case explicitly. If the server
returns the wrong number of joints or any non-finite value (such as NaN),
Monty stops the program immediately.

Use the observation field names from the policy's training configuration.
Because an openpi server compiles its model on the first request, allow a
longer timeout (one or two minutes) for that initial call.

`robot.ask` only returns action data; it never commands hardware directly.

## Moving while the policy thinks

`robot.drive` uses the same schedule configuration as `rehearse` but runs on
the real clock. It dispatches policy requests in the background while your
robot continues executing the actions already buffered from the previous
response.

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

You provide the `send` callback, which is the only function that actually
sends commands to your hardware. When no action is available, `drive` passes
`missing` to `send` so that your callback can hold the robot still. Validate
every step against your hardware joint limits inside `send` as well.

`drive` records the latency of every policy response. You can feed those
measured latencies back into `rehearse` to test different schedules offline.
