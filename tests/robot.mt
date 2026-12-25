# The robot package. The rotation numbers were worked out by SciPy.

use "robot"

fn close(a: num[], b: num[]) -> bool {
  return (Column(a) near Column(b) within 0.00000001).all()
}

let r = robot.from_rpy("base", "wrist", {
  roll: 0.1 as num[rad],
  pitch: -0.7 as num[rad],
  yaw: 2.9 as num[rad],
})
let s = robot.from_axis_angle("wrist", "tool", {
  x: 0.4 as num[rad],
  y: -1.1 as num[rad],
  z: 0.3 as num[rad],
})
let both = robot.then(r, s)

test "roll, pitch and yaw make the same quaternion as SciPy" {
  assert close(robot.to_xyzw(r), [0.345631191, 0.005338454, 0.933427225, 0.096042682])
  assert close(robot.to_wxyz(r), [0.096042682, 0.345631191, 0.005338454, 0.933427225])
}

test "an axis and angle make the same quaternion as SciPy" {
  assert close(robot.to_xyzw(s), [0.188053455, -0.517147002, 0.141040091, 0.822983942])
}

test "one rotation after another agrees with SciPy" {
  let turn = robot.to_rpy(both)
  assert close(
    [turn.roll as num, turn.pitch as num, turn.yaw as num],
    [-2.821824346, -1.305587413, -0.03869366],
  )
  let axis = robot.to_axis_angle(both)
  assert close(
    [axis.x as num, axis.y as num, axis.z as num],
    [-2.30354514, -0.238893142, -1.764319642],
  )
  let same = robot.from_rpy("base", "tool", turn)
  assert robot.angle_between(both, same) as num < 0.0000001
}

test "a direction turns as SciPy turns it" {
  let v: robot.Vec["wrist"] = {frame: "wrist", x: 1, y: 2, z: 3}
  let out: robot.Vec["base"] = robot.turn(r, v)
  assert close([out.x as num, out.y as num, out.z as num], [0.844961056, -1.949274968, 3.079994791])
}

test "the angle between two rotations is SciPy's" {
  let other = robot.from_wxyz("base", "wrist", s.qw, s.qx, s.qy, s.qz)
  assert robot.angle_between(r, other) as num near 2.5887208171847482 within 0.00000001
}

test "a matrix and its first two columns give the rotation back" {
  let rows = [
    [-0.742629767, -0.175607436, 0.646268565],
    [0.18298798, -0.981494608, -0.056424577],
    [0.644217687, 0.076356809, 0.761021162],
  ]
  assert robot.angle_between(r, robot.from_matrix("base", "wrist", rows)) as num < 0.0000001
  let x = rows.map(fn(row: num[]) => row[0] * 2)
  let y = rows.map(fn(row: num[]) => row[1] + row[0])
  assert robot.angle_between(r, robot.from_axes("base", "wrist", x, y)) as num < 0.0000001
}

test "every branch of the matrix conversion agrees with the quaternion" {
  let half: num[rad] = 3.1
  for axis in [{x: 1, y: 0, z: 0}, {x: 0, y: 1, z: 0}, {x: 0, y: 0, z: 1}] {
    let q = robot.from_axis_angle("a", "b", {x: half * axis.x, y: half * axis.y, z: half * axis.z})
    fn column(x: num[m], y: num[m], z: num[m]) -> num[] {
      let v = robot.turn(q, {frame: "b", x: x, y: y, z: z})
      return [v.x as num, v.y as num, v.z as num]
    }
    let one: num[m] = 1
    let none: num[m] = 0
    let cols = [column(one, none, none), column(none, one, none), column(none, none, one)]
    let rows = range(3).map(fn(i: num) => cols.map(fn(c: num[]) => c[i]))
    assert robot.angle_between(q, robot.from_matrix("a", "b", rows)) as num < 0.000001
  }
}

test "a negative quaternion is the short way round unless asked" {
  let long = robot.from_wxyz("a", "b", -0.5, 0.8660254037844386, 0, 0)
  let short = robot.to_axis_angle(long)
  assert short.x as num near -2.0943951023931957
  assert robot.to_axis_angle(long, long: true).x as num near 4.1887902047863905
}

test "a quaternion that is not a rotation is refused" {
  assert fails {
    robot.from_xyzw("a", "b", 1, 1, 0, 0)
  }
}

test "a pose and its inverse cancel" {
  let p = robot.pose(r, {frame: "base", x: 1 as num[m], y: 2 as num[m], z: -1 as num[m]})
  let nowhere = robot.chain(p, robot.invert_pose(p))
  assert abs(nowhere.x) as num < 0.0000001
  assert abs(nowhere.y) as num < 0.0000001
  assert abs(nowhere.z) as num < 0.0000001
  assert nowhere.qw near 1
  let there = robot.place(p, {frame: "wrist", x: 1 as num[m], y: 2 as num[m], z: 3 as num[m]})
  assert there.x as num near 1.844961056 within 0.00000001
}

test "nearest picks the closest row of another sensor" {
  let frames: Column[num[s]] = Column([0, 0.1, 0.2, 0.3])
  let reads: Column[num[s]] = Column([0.01, 0.04, 0.06, 0.29])
  assert robot.nearest(frames, reads, 0.05 as num[s]).list() == [0, 0, 1, 3]
  assert fails {
    robot.nearest(frames, reads, 0.02 as num[s])
  }
  assert fails {
    robot.nearest(frames[Column([1, 0])], reads, 1 as num[s])
  }
}

test "resample reads between two values" {
  let t: Column[num[s]] = Column([0, 1, 3])
  let v: Column[num[rad]] = Column([0, 10, 30])
  let at: Column[num[s]] = Column([0, 0.5, 1, 2, 3])
  let out: Column[num[rad]] = robot.resample(t, v, at)
  assert (out as Column[num]).list() == [0, 5, 10, 20, 30]
  assert fails {
    robot.resample(t, v, Column([3.5]) as Column[num[s]])
  }
}

test "a time stored in single precision still counts as the last one" {
  let t = Column([0, 9.979999542236328]) as Column[num[s]]
  let v = Column([1, 2])
  assert robot.resample(t, v, Column([9.98]) as Column[num[s]]).list() == [2]
  assert fails {
    robot.resample(t, v, Column([9.981]) as Column[num[s]])
  }
}

test "ticks are evenly spaced" {
  assert (robot.ticks(3, 10 as num[1/s]) as Column[num]).list() == [0, 0.1, 0.2]
}

test "the statistics are what training code computes" {
  let c: Column[num[rad]] = Column([1, 2.5, -3, 4, 0.5])
  let found = robot.stats(c)
  assert found.mean as num near 1
  assert found.std as num near 2.345207879911715
  assert found.low as num near -2.86
  assert found.high as num near 3.94
}

test "a column goes to the policy's scale and back" {
  let c: Column[num[rad]] = Column([1, 2.5, -3, 4, 0.5])
  let found = robot.stats(c)
  assert (robot.unstandardise(robot.standardise(c, found), found) near c).all()
  assert (robot.unsqueeze(robot.squeeze(c, found), found) near c).all()
  assert robot.standardise(c, found).mean() near 0
  let still: Column[num[rad]] = Column([2, 2])
  assert robot.standardise(still, robot.stats(still)).list() == [0, 0]
}

type Step = {x: num}

fn blend(old: Step, new: Step) -> Step {
  return {x: (old.x + new.x) / 2}
}

test "a new chunk is laid over the old one from now on" {
  let old = Table({x: [10, 20]})
  let new = Table({x: [0, 0, 30, 40]})
  assert robot.merge(old, new, 1, blend).x.list() == [5, 25, 40]
}

fn rehearse(took: num[s], ask_at: num, deadline: num[s]) -> robot.Report {
  return robot.rehearse(
    20,
    {rate: 10 as num[1/s], ask_at: ask_at, deadline: deadline},
    fn(call: num) => took,
    fn(tick: num) => tick,
    fn(tick: num) => Table({x: range(tick, tick + 8)}),
    blend,
    fn(step: Step?) {
    },
  )
}

test "asking early hides the policy's delay" {
  # Three ticks of thinking. Asked with nothing left, the arm stops for them.
  let late = rehearse(0.3 as num[s], 0, 1 as num[s])
  let early = rehearse(0.3 as num[s], 3, 1 as num[s])
  assert early.starved == 3
  assert late.starved > early.starved
}

test "an answer past its deadline is never run" {
  let report = rehearse(0.5 as num[s], 3, 0.2 as num[s])
  assert report.starved == 20
  assert report.late == 9
}

test "each step runs on the tick it was meant for" {
  let ran: num[] = []
  robot.rehearse(
    12,
    {rate: 10 as num[1/s], ask_at: 3, deadline: 1 as num[s]},
    fn(call: num) => 0.2 as num[s],
    fn(tick: num) => tick,
    fn(tick: num) => Table({x: range(tick, tick + 6)}),
    blend,
    fn(step: Step?) {
      ran.push((step ?? {x: -1}).x)
    },
  )
  assert ran == [-1, -1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
}
