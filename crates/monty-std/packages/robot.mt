# Robot data and learned policies: frames and rotations that cannot be
# mixed up, sensor logs lined up in time, LeRobot episodes as tables, and
# action chunks run against a clock.
#
#     use "robot"
#     let raw = robot.episode("~/data/pusht", 0)
#     let log = raw as Table[{timestamp: num[s], action_0: num}]
#
# A frame is a written-out string in the type, so a pose of the tool in the
# base is a Pose["base", "tool"] and cannot be used as anything else.

use "math"

## Multiply an angle in radians by this to have it in degrees.
let deg_per_rad: num[deg/rad] = 57.29577951308232

## Multiply an angle in degrees by this to have it in radians.
let rad_per_deg: num[rad/deg] = 0.017453292519943295

## Multiply a length in millimetres by this to have it in metres.
let m_per_mm: num[m/mm] = 0.001

# ---- frames and rotations -----------------------------------------------

## A point or a direction, and the frame its numbers are measured in.
type Vec[F] = {frame: F, x: num[m], y: num[m], z: num[m]}

## A rotation that takes a direction measured in from and gives it
## measured in into. It is a unit quaternion whose parts are named, so
## the order they are stored in is never a question.
type Rotation[A, B] = {into: A, from: B, qw: num, qx: num, qy: num, qz: num}

## Where from sits in into, a rotation and an offset. A Pose goes
## wherever a [Rotation] does, and a Table of them is a trajectory.
type Pose[A, B] = {
  into: A,
  from: B,
  x: num[m],
  y: num[m],
  z: num[m],
  qw: num,
  qx: num,
  qy: num,
  qz: num,
}

## A rotation as an axis scaled by its angle.
type AxisAngle = {x: num[rad], y: num[rad], z: num[rad]}

## Turns about the fixed x, then y, then z axes, as URDF writes them.
type Rpy = {roll: num[rad], pitch: num[rad], yaw: num[rad]}

## A rotation from a quaternion stored w first, as MuJoCo and Eigen's
## constructor have it. The four must already have a length close to 1,
## which numbers that are something else rarely do.
fn from_wxyz[A: lit, B: lit](into: A, from: B, w: num, x: num, y: num, z: num) -> Rotation[A, B] {
  let size = math.sqrt(w * w + x * x + y * y + z * z)
  if abs(size - 1) > 0.01 {
    fail("a rotation's quaternion has length 1, and this one has ${round(size, 4)}")
  }
  return {into: into, from: from, qw: w / size, qx: x / size, qy: y / size, qz: z / size}
}

## A rotation from a quaternion stored w last, as ROS, SciPy and PyBullet
## have it.
fn from_xyzw[A: lit, B: lit](into: A, from: B, x: num, y: num, z: num, w: num) -> Rotation[A, B] {
  return from_wxyz(into, from, w, x, y, z)
}

## A rotation from an axis scaled by its angle.
fn from_axis_angle[A: lit, B: lit](into: A, from: B, turn: AxisAngle) -> Rotation[A, B] {
  let x = turn.x as num
  let y = turn.y as num
  let z = turn.z as num
  let angle = math.sqrt(x * x + y * y + z * z)
  # sin(a / 2) / a runs into 0 / 0 at no turn at all, where it is a half.
  let scale = if angle < 0.00000001 { 0.5 } else { math.sin(angle / 2) / angle }
  return from_wxyz(into, from, math.cos(angle / 2), x * scale, y * scale, z * scale)
}

## A rotation from roll, pitch and yaw.
fn from_rpy[A: lit, B: lit](into: A, from: B, turn: Rpy) -> Rotation[A, B] {
  let r = (turn.roll as num) / 2
  let p = (turn.pitch as num) / 2
  let y = (turn.yaw as num) / 2
  let cr = math.cos(r)
  let sr = math.sin(r)
  let cp = math.cos(p)
  let sp = math.sin(p)
  let cy = math.cos(y)
  let sy = math.sin(y)
  return from_wxyz(
    into,
    from,
    cr * cp * cy + sr * sp * sy,
    sr * cp * cy - cr * sp * sy,
    cr * sp * cy + sr * cp * sy,
    cr * cp * sy - sr * sp * cy,
  )
}

## A rotation from where from's x and y axes point in into, the six
## numbers many policies answer with. These are the first two columns of
## the matrix. A model that was trained on its first two rows gives the
## inverse, so [invert] what this returns. The axes are squared up first.
fn from_axes[A: lit, B: lit](into: A, from: B, x_axis: num[], y_axis: num[]) -> Rotation[A, B] {
  let x = _unit(x_axis)
  let along = _dot(x, y_axis)
  let y = _unit(range(3).map(fn(i: num) => y_axis[i] - along * x[i]))
  let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]]
  return from_matrix(into, from, [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]])
}

## A rotation from a 3 by 3 matrix given as its rows.
fn from_matrix[A: lit, B: lit](into: A, from: B, m: num[][]) -> Rotation[A, B] {
  # Each part of the quaternion can be found from the matrix, and dividing
  # by the largest of them is the choice that loses no digits.
  let sizes = [
    1 + m[0][0] + m[1][1] + m[2][2],
    1 + m[0][0] - m[1][1] - m[2][2],
    1 - m[0][0] + m[1][1] - m[2][2],
    1 - m[0][0] - m[1][1] + m[2][2],
  ]
  let best = max(sizes[0], sizes[1], sizes[2], sizes[3])
  let s = 2 * math.sqrt(best)
  let wx = m[2][1] - m[1][2]
  let wy = m[0][2] - m[2][0]
  let wz = m[1][0] - m[0][1]
  let xy = m[0][1] + m[1][0]
  let xz = m[0][2] + m[2][0]
  let yz = m[1][2] + m[2][1]
  if best == sizes[0] {
    return from_wxyz(into, from, s / 4, wx / s, wy / s, wz / s)
  }
  if best == sizes[1] {
    return from_wxyz(into, from, wx / s, s / 4, xy / s, xz / s)
  }
  if best == sizes[2] {
    return from_wxyz(into, from, wy / s, xy / s, s / 4, yz / s)
  }
  return from_wxyz(into, from, wz / s, xz / s, yz / s, s / 4)
}

fn _dot(a: num[], b: num[]) -> num {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn _unit(a: num[]) -> num[] {
  let size = math.sqrt(_dot(a, a))
  if size < 0.000001 {
    fail("an axis of length 0 points nowhere")
  }
  return a.map(fn(v: num) => v / size)
}

## The quaternion, w first.
fn to_wxyz[A, B](r: Rotation[A, B]) -> num[] {
  return [r.qw, r.qx, r.qy, r.qz]
}

## The quaternion, w last.
fn to_xyzw[A, B](r: Rotation[A, B]) -> num[] {
  return [r.qx, r.qy, r.qz, r.qw]
}

## The axis scaled by the angle. A quaternion and its negative are the same
## rotation, and this takes the shorter way round, so the angle is at most
## pi. Some training code skips that step and lets the angle reach 2 * pi.
## A policy trained that way wants long: true.
fn to_axis_angle[A, B](r: Rotation[A, B], long: bool = false) -> AxisAngle {
  let flip = if r.qw < 0 and not long { -1 } else { 1 }
  let size = math.sqrt(r.qx * r.qx + r.qy * r.qy + r.qz * r.qz)
  let angle = 2 * math.atan2(size, r.qw * flip)
  let scale = if size < 0.00000001 { 2 * flip } else { flip * angle / size }
  return {
    x: r.qx * scale as num[rad],
    y: r.qy * scale as num[rad],
    z: r.qz * scale as num[rad],
  }
}

## Roll, pitch and yaw. With the pitch at a quarter turn, roll and yaw turn
## about the same axis and only their sum means anything.
fn to_rpy[A, B](r: Rotation[A, B]) -> Rpy {
  let sine = 2 * (r.qw * r.qy - r.qz * r.qx)
  let roll = math.atan2(2 * (r.qw * r.qx + r.qy * r.qz), 1 - 2 * (r.qx * r.qx + r.qy * r.qy))
  let yaw = math.atan2(2 * (r.qw * r.qz + r.qx * r.qy), 1 - 2 * (r.qy * r.qy + r.qz * r.qz))
  return {
    roll: roll as num[rad],
    pitch: math.asin(max(-1, min(1, sine))) as num[rad],
    yaw: yaw as num[rad],
  }
}

## The rotation the other way.
fn invert[A, B](r: Rotation[A, B]) -> Rotation[B, A] {
  return {into: r.from, from: r.into, qw: r.qw, qx: -r.qx, qy: -r.qy, qz: -r.qz}
}

## One rotation after another. The frame in the middle has to be the same
## one, which the types check.
fn then[A, B, C](a: Rotation[A, B], b: Rotation[B, C]) -> Rotation[A, C] {
  return {
    into: a.into,
    from: b.from,
    qw: a.qw * b.qw - a.qx * b.qx - a.qy * b.qy - a.qz * b.qz,
    qx: a.qw * b.qx + a.qx * b.qw + a.qy * b.qz - a.qz * b.qy,
    qy: a.qw * b.qy - a.qx * b.qz + a.qy * b.qw + a.qz * b.qx,
    qz: a.qw * b.qz + a.qx * b.qy - a.qy * b.qx + a.qz * b.qw,
  }
}

## A direction measured in the other frame. An offset plays no part, so use
## [place] for a point.
fn turn[A, B](r: Rotation[A, B], v: Vec[B]) -> Vec[A] {
  let tx = 2 * (r.qy * v.z - r.qz * v.y)
  let ty = 2 * (r.qz * v.x - r.qx * v.z)
  let tz = 2 * (r.qx * v.y - r.qy * v.x)
  return {
    frame: r.into,
    x: v.x + r.qw * tx + r.qy * tz - r.qz * ty,
    y: v.y + r.qw * ty + r.qz * tx - r.qx * tz,
    z: v.z + r.qw * tz + r.qx * ty - r.qy * tx,
  }
}

## A pose from a rotation and where from's origin sits in into.
fn pose[A, B](r: Rotation[A, B], at: Vec[A]) -> Pose[A, B] {
  return {
    into: r.into,
    from: r.from,
    x: at.x,
    y: at.y,
    z: at.z,
    qw: r.qw,
    qx: r.qx,
    qy: r.qy,
    qz: r.qz,
  }
}

## A point measured in the other frame.
fn place[A, B](p: Pose[A, B], v: Vec[B]) -> Vec[A] {
  let moved = turn(p, v)
  return {frame: p.into, x: moved.x + p.x, y: moved.y + p.y, z: moved.z + p.z}
}

## One pose after another, so the tool in the base from the wrist in the
## base and the tool in the wrist.
fn chain[A, B, C](a: Pose[A, B], b: Pose[B, C]) -> Pose[A, C] {
  return pose(then(a, b), place(a, {frame: b.into, x: b.x, y: b.y, z: b.z}))
}

## The pose the other way, the base in the tool from the tool in the base.
fn invert_pose[A, B](p: Pose[A, B]) -> Pose[B, A] {
  let back = invert(p)
  let at = turn(back, {frame: p.into, x: -p.x, y: -p.y, z: -p.z})
  return pose(back, at)
}

## The angle that takes one rotation to the other, from 0 to pi.
fn angle_between[A, B](a: Rotation[A, B], b: Rotation[A, B]) -> num[rad] {
  let step = then(invert(a), b)
  let size = math.sqrt(step.qx * step.qx + step.qy * step.qy + step.qz * step.qz)
  return 2 * math.atan2(size, abs(step.qw)) as num[rad]
}

# ---- time ---------------------------------------------------------------

## For each time in want, the row of have closest to it. Two sensors
## never tick together, so this picks the frame that goes with each reading.
## A time with nothing within the limit stops the program.
##
##     let seen = frames[robot.nearest(frames.t, log.t, gap)]
fn nearest(have: Column[num[s]], want: Column[num[s]], within: num[s]) -> Column[num] {
  _rising(have)
  _rising(want)
  if len(have) == 0 and len(want) > 0 {
    fail("there are no rows to line up with")
  }
  let times = have.list()
  let out: num[] = []
  let at = 0
  for t in want {
    while at + 1 < len(times) and abs(times[at + 1] - t) <= abs(times[at] - t) {
      at = at + 1
    }
    if abs(times[at] - t) > within {
      fail("nothing within ${within} s of ${t} s, the closest is at ${times[at]} s")
    }
    out.push(at)
  }
  return Column(out)
}

## Readings taken at t as they would have been at the times at, on a
## straight line between neighbours. A time outside the readings stops the
## program. An angle that wraps from pi to -pi has to be unwrapped first.
fn resample[U](t: Column[num[s]], values: Column[num[U]], at: Column[num[s]]) -> Column[num[U]] {
  _rising(t)
  _rising(at)
  if len(t) != len(values) {
    fail("there are ${len(t)} times and ${len(values)} values")
  }
  let times = t.list()
  let held = values.list()
  let out: num[U][] = []
  let i = 0
  if len(times) == 0 and len(at) > 0 {
    fail("there are no readings to draw a line between")
  }
  for asked in at {
    # A log that keeps its times in single precision has its last one a hair
    # early, so 9.98 s has to count as inside a log ending at 9.9799995.
    let hair = 0.0000001 * max(abs(times[0]), abs(times[-1]))
    if asked < times[0] - hair or asked > times[-1] + hair {
      fail("${asked} s is outside the readings, which run from ${times[0]} s to ${times[-1]} s")
    }
    let want = max(times[0], min(times[-1], asked))
    while i + 2 < len(times) and times[i + 1] <= want {
      i = i + 1
    }
    if want == times[i] {
      out.push(held[i])
    } else {
      let part = (want - times[i]) / (times[i + 1] - times[i])
      out.push(held[i] + (held[i + 1] - held[i]) * part)
    }
  }
  return Column(out)
}

## Evenly spaced times, count of them, the first at start.
fn ticks(count: num, rate: num[1/s], start: num[s] = 0) -> Column[num[s]] {
  return Column(range(count)) / rate + start
}

fn _rising(t: Column[num[s]]) {
  if len(t) > 1 and not (t[1:] > t[:-1]).all() {
    fail("times have to rise from row to row")
  }
}

# ---- the scale a policy was trained in ----------------------------------

## What one column of training data looked like. low and high are its
## smallest and largest values, or its 1st and 99th percentiles, whichever
## the policy was trained with.
type Stats[U] = {mean: num[U], std: num[U], low: num[U], high: num[U]}

## The statistics of a column, with the 1st and 99th percentiles as its low
## and high.
fn stats[U](c: Column[num[U]]) -> Stats[U] {
  let sorted = c.list().sort()
  let mean = c.mean()
  # Training code divides by n and not n - 1 here.
  let variance = ((c - mean) * (c - mean)).mean()
  return {
    mean: mean,
    std: math.sqrt(variance as num) as num[U],
    low: _percentile(sorted, 0.01),
    high: _percentile(sorted, 0.99),
  }
}

fn _percentile[U](sorted: num[U][], q: num) -> num[U] {
  let at = q * (len(sorted) - 1)
  let i = min(floor(at), max(len(sorted) - 2, 0))
  let next = min(i + 1, len(sorted) - 1)
  return sorted[i] + (sorted[next] - sorted[i]) * (at - i)
}

# A column that never moved has a spread of 0. Dividing by 1 leaves it at 0,
# where dividing by 0 would leave no answer.
fn _spread_or_one[U](spread: num[U]) -> num[U] {
  return if spread == 0 { 1 as num[U] } else { spread }
}

## How many spreads each value sits from the training mean. The unit goes,
## so a normalised column cannot be sent to a motor by mistake.
fn standardise[U](c: Column[num[U]], s: Stats[U]) -> Column[num] {
  return (c - s.mean) / _spread_or_one(s.std)
}

## A policy's answer back in the unit the robot works in.
fn unstandardise[U](c: Column[num], s: Stats[U]) -> Column[num[U]] {
  return c * _spread_or_one(s.std) + s.mean
}

## Low to high as -1 to 1.
fn squeeze[U](c: Column[num[U]], s: Stats[U]) -> Column[num] {
  return (c - s.low) / _spread_or_one(s.high - s.low) * 2 - 1
}

## -1 to 1 back as low to high.
fn unsqueeze[U](c: Column[num], s: Stats[U]) -> Column[num[U]] {
  return (c + 1) / 2 * _spread_or_one(s.high - s.low) + s.low
}

# ---- LeRobot datasets ---------------------------------------------------

## A Parquet file as an object of columns, which `as` makes a [Table]. A
## number that is not finite comes out as missing.
native fn parquet(path: str) -> Json needs { Fs }

native fn _read_json(path: str) -> Json needs { Fs }
native fn _dataset_columns(root: str) -> str[] needs { Fs }
native fn _stats_data(root: str) -> Json needs { Fs }
native fn _episode_data(root: str, index: num) -> Json needs { Fs }
native fn _cameras(root: str) -> str[] needs { Fs }
native fn _frames(root: str, index: num, camera: str, every: num) -> Image[] needs { Fs, Proc }

## What a LeRobot v3 dataset says about itself.
type Info = {
  robot_type: str?,
  fps: num[1/s],
  total_episodes: num,
  total_frames: num,
}

## The description of a LeRobot v3 dataset in a folder on this machine.
fn info(root: str) -> Info {
  return _read_json("${root}/meta/info.json") as Info
}

## The names an episode's row type can use. A dot becomes an underscore, and
## each joint of a vector also has a column of its own, so "action" with a
## joint "elbow.pos" gives action and action_elbow_pos.
fn columns(root: str) -> str[] {
  return _dataset_columns(root)
}

## One episode of a LeRobot v3 dataset, without its camera frames. Name the
## columns and units wanted with `as Table[...]`, and the rest are left out.
## The dataset does not record units, so check them against the robot's own
## documentation.
fn episode(root: str, index: num) -> Json {
  return _episode_data(root, index)
}

## The names of a LeRobot v3 dataset's cameras, for [frames].
fn cameras(root: str) -> str[] {
  return _cameras(root)
}

## What one camera saw in an episode. Image i goes with row i of [episode].
## Pass every to keep only one row in that many, so with 10 image i goes with
## row 10 * i. This needs ffmpeg.
fn frames(root: str, index: num, camera: str, every: num where it >= 1 = 1) -> Image[] {
  return _frames(root, index, camera, every)
}

## The training statistics of every number in the dataset, under the names
## that [columns] gives, with the smallest and largest values as low and
## high. The dataset records no units, so put one on with `as`.
##
##     let all = robot.dataset_stats(root)
##     let elbow = all["action_elbow_pos"] as robot.Stats[num[deg]]
fn dataset_stats(root: str) -> Map[str, Stats[num]] {
  return _stats_data(root) as Map[str, Stats[num]]
}

# ---- policies that answer in chunks -------------------------------------

## A new chunk of actions laid over what is left of the old one. skip is
## how many of the new steps are already in the past, because the robot kept
## moving while the policy thought. Where both have a step, blend is given
## the old one and the new one.
fn merge[S](
  left: Table[S],
  new: Table[S],
  skip: num,
  blend: fn(S, S) -> S,
) -> Table[S] {
  let fresh = new.drop(skip)
  let out: S[] = []
  for i in range(len(fresh)) {
    out.push(if i < len(left) { blend(left[i], fresh[i]) } else { fresh[i] })
  }
  return Table(out)
}

## How a policy is run. It is asked again once ask_at steps or fewer are
## left. It is given up on once deadline has passed.
type Schedule = {rate: num[1/s], ask_at: num, deadline: num[s]}

## What happened in a [rehearse]. starved counts the ticks with no action
## to run, and late the calls that were given up on.
type Report = {ticks: num, asked: num, late: num, starved: num}

## Run a policy against a pretend clock, to see whether it keeps up before
## it drives anything. latency gives how long each call takes, by its
## number, so measured times can be replayed. On every tick act is given
## the step to run, or missing when there is none and the robot has to hold.
fn rehearse[O, S](
  ticks: num,
  plan: Schedule,
  latency: fn(num) -> num[s],
  observe: fn(num) -> O,
  policy: fn(O) -> Table[S],
  blend: fn(S, S) -> S,
  act: fn(S?) -> nil,
) -> Report {
  let queue: Table[S] = Table()
  let coming: Table[S] = Table()
  let waiting = false
  let missed = false
  let asked_on = 0
  let lands_on = 0
  let asked = 0
  let late = 0
  let starved = 0
  for tick in range(ticks) {
    if waiting and tick >= lands_on {
      waiting = false
      if missed {
        late = late + 1
      } else {
        queue = merge(queue, coming, tick - asked_on, blend)
      }
    }
    if not waiting and len(queue) <= plan.ask_at {
      coming = policy(observe(tick))
      asked_on = tick
      let took = latency(asked)
      missed = took > plan.deadline
      # Rounded first, because 0.1 s at 30 a second is a hair over 3 ticks
      # in doubles and would land on the 4th.
      let wait = round(min(took, plan.deadline) * plan.rate, 6)
      lands_on = tick + -floor(-wait)
      asked = asked + 1
      waiting = true
      if lands_on == tick and not missed {
        waiting = false
        queue = merge(queue, coming, 0, blend)
      }
    }
    if len(queue) > 0 {
      act(queue[0])
      queue = queue.drop(1)
    } else {
      starved = starved + 1
      act(missing)
    }
  }
  return {ticks: ticks, asked: asked, late: late, starved: starved}
}

# ---- openpi servers -----------------------------------------------------

# A question on its way to a policy. Letting go of one hangs up on the server.
native type _Call

native fn _open(url: str, key: str, deadline: num) -> {about: Json, socket: Socket} needs { Net }
native fn _infer[P, O](p: P, seen: O, deadline: num) -> {rest: Json, steps: Json, took: num}? needs { Net }
native fn _start[P, O](p: P, seen: O, deadline: num) -> _Call needs { Net }
native fn _poll(call: _Call) -> {failed: str, late: bool, steps: Json, took: num}?
native fn _now() -> num needs { Clock }
native fn _wait(until: num) -> nil needs { Clock }

## A policy served by openpi, from [openpi]. joints names the actions in the
## order the policy gives them, and about is what the server said of itself.
type Policy = {
  url: str,
  key: str,
  joints: str[],
  channels_first: bool,
  about: Json,
  socket: Socket,
}

## One reply to [ask]. steps is an object of columns named by the policy's
## joints, so `as Table[Step]` makes it a chunk of actions. took is the time
## from sending to having the reply, and rest is whatever else came back.
type Answer = {steps: Json, took: num[s], rest: Json}

## Connect to an openpi policy server, such as "ws://192.168.1.20:8000". The
## server does not name its actions, so joints does, in the order of the
## robot the policy was trained on.
##
## Images go channels first, the one order that openpi's ALOHA, DROID and
## LIBERO policies all take. Turn channels_first off for a policy of your own
## that wants them last.
fn openpi(url: str, joints: str[], key: str = "", channels_first: bool = true) -> Policy {
  let met = _open(url, key, 10)
  return {
    url: url,
    key: key,
    joints: joints,
    channels_first: channels_first,
    about: met.about,
    socket: met.socket,
  }
}

## Send one observation and wait for the actions. An observation is a record
## with the names the policy was trained on, quoted when they hold a slash,
## and its values are images, numbers, lists of numbers and text.
##
## The answer is missing when the deadline passes first, because a robot has
## to carry on without it. A reply with the wrong number of joints or a
## number that is not finite is an error. A server compiles its model on the
## first call, so give that one a minute or two.
##
## Nothing here moves a robot. It gives back numbers.
fn ask[O](p: Policy, seen: O, deadline: num[s] = 10) -> Answer? {
  let got = _infer(p, seen, deadline as num)
  if got == missing {
    return missing
  }
  return {steps: got.steps, took: got.took as num[s], rest: got.rest}
}

## End the conversation. The next [ask] opens a new one.
fn hang_up(p: Policy) -> nil {
  p.socket.close()
}

## What happened in a [drive]. ticks, asked, late and starved count as they
## do in a [Report]. skipped counts the ticks that passed while observe or
## act was still busy, and took holds how long each answer needed.
type Drive = {ticks: num, asked: num, late: num, starved: num, skipped: num, took: num[s][]}

## Run a policy on the real clock. The policy thinks in the background while
## the steps it already gave go on. On every tick act is given the step to
## run, or missing when there is none and the robot has to hold.
##
## read turns a reply into steps, as `fn(raw: Json) => raw as Table[Step]`
## does. An answer that needs more time than the plan's deadline is dropped.
## When the policy fails, act is given missing once more before the program
## stops.
##
## Use [ask] once first, because a server compiles its model on that call. To
## try a plan with nothing connected, give took to [rehearse].
fn drive[O, S](
  ticks: num,
  plan: Schedule,
  p: Policy,
  observe: fn(num) -> O,
  read: fn(Json) -> Table[S],
  blend: fn(S, S) -> S,
  act: fn(S?) -> nil,
) -> Drive {
  let rate = plan.rate as num
  let queue: Table[S] = Table()
  let took: num[s][] = []
  let call: _Call? = missing
  let asked_on = 0
  let asked = 0
  let late = 0
  let starved = 0
  let skipped = 0
  let tick = 0
  let start = _now()
  while tick < ticks {
    _wait(start + tick / rate)
    if call != missing {
      let got = _poll(call)
      if got != missing {
        call = missing
        if got.failed != "" {
          act(missing)
          fail(got.failed)
        } else if got.late {
          late = late + 1
        } else {
          took.push(got.took as num[s])
          queue = merge(queue, read(got.steps), tick - asked_on, blend)
        }
      }
    }
    if call == missing and len(queue) <= plan.ask_at {
      call = _start(p, observe(tick), plan.deadline as num)
      asked_on = tick
      asked = asked + 1
    }
    if len(queue) > 0 {
      act(queue[0])
      queue = queue.drop(1)
    } else {
      starved = starved + 1
      act(missing)
    }
    let next = tick + 1
    let due = min(ticks, floor((_now() - start) * rate))
    if due > next {
      skipped = skipped + due - next
      queue = queue.drop(due - next)
      next = due
    }
    tick = next
  }
  return {
    ticks: ticks,
    asked: asked,
    late: late,
    starved: starved,
    skipped: skipped,
    took: took,
  }
}
