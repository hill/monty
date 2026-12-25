# A camera on a robot's wrist sees a crystal, and a needle has to touch it.
# A pose's type names its two frames, so a chain in the wrong order does not
# compile. The gap between two views shows how far to trust the answer.
# Run: monty run demos/robots/find_crystal.mt

use "math"
use "robot"

type View = {
  wrist: robot.Pose["base", "wrist"],
  seen: robot.Vec["camera"],
}

let quarter: num[deg] = 90
let mm_per_m: num[mm/m] = 1000

## The camera looks along the wrist's x axis from 60 mm in front of it.
let camera = robot.pose(
  robot.from_rpy("wrist", "camera", {roll: 0, pitch: quarter * robot.rad_per_deg, yaw: 0}),
  {frame: "wrist", x: 0.06 as num[m], y: 0, z: 0.02 as num[m]},
)

fn wrist(yaw: num[deg], x: num[m], y: num[m]) -> robot.Pose["base", "wrist"] {
  let facing = robot.from_rpy("base", "wrist", {roll: 0, pitch: 0, yaw: yaw * robot.rad_per_deg})
  return robot.pose(facing, {frame: "base", x: x, y: y, z: 0.3 as num[m]})
}

# Synthetic views of a crystal at 0.5, 0.1, 0.25 m, each a millimetre or so out.
let views: View[] = [
  {
    wrist: wrist(0 as num[deg], 0.2 as num[m], 0.1 as num[m]),
    seen: {frame: "camera", x: 0.0702 as num[m], y: 0.0006 as num[m], z: 0.2411 as num[m]},
  },
  {
    wrist: wrist(quarter, 0.5 as num[m], -0.2 as num[m]),
    seen: {frame: "camera", x: 0.0697 as num[m], y: -0.0005 as num[m], z: 0.2392 as num[m]},
  },
]

## The checker refuses the camera before the wrist, and a point measured in
## the wrist.
fn locate(v: View) -> robot.Vec["base"] {
  return robot.place(robot.chain(v.wrist, camera), v.seen)
}

fn middle(a: robot.Vec["base"], b: robot.Vec["base"]) -> robot.Vec["base"] {
  return {frame: "base", x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, z: (a.z + b.z) / 2}
}

fn gap(a: robot.Vec["base"], b: robot.Vec["base"]) -> num[m] {
  let x = a.x - b.x
  let y = a.y - b.y
  let z = a.z - b.z
  return math.sqrt((x * x + y * y + z * z) as num) as num[m]
}

fn main() {
  let a = locate(views[0])
  let b = locate(views[1])
  let at = middle(a, b)
  let shown = [at.x, at.y, at.z].map(fn(v: num[m]) => round((v * mm_per_m) as num, 1))
  print("synthetic views put the crystal at ${shown} mm in the base")
  let apart = gap(a, b) * mm_per_m
  print("the views disagree by ${round(apart as num, 1)} mm")
  let needle: num[mm] = 5
  print(if apart < needle / 2 { "close enough for a 5 mm needle" } else { "calibrate the camera first" })
}

test "both views agree with where the crystal was put" {
  let truth: robot.Vec["base"] = {frame: "base", x: 0.5 as num[m], y: 0.1 as num[m], z: 0.25 as num[m]}
  for v in views {
    assert (gap(locate(v), truth) * mm_per_m) as num < 2
  }
}

test "a point goes out to the camera and back" {
  let back = robot.place(robot.invert_pose(robot.chain(views[1].wrist, camera)), locate(views[1]))
  assert back.z as num near 0.2392 within 0.000001
}
