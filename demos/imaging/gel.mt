# Sizes and amounts of DNA from a gel, read against a ladder.
# Run: monty run demos/imaging/gel.mt, with a .png to write the gel to.
#
# The gel is synthetic. This file draws it, so the sizes and amounts in every
# lane are known.

use "imaging"
use "math"
use "stats"
use "sys"

type Fragment = {
  size: num,
  mass: num,
}

## Sizes in base pairs and masses in nanograms.
let ladder: Fragment[] = [
  {size: 10000, mass: 40},
  {size: 6000, mass: 40},
  {size: 4000, mass: 40},
  {size: 3000, mass: 100},
  {size: 2000, mass: 40},
  {size: 1500, mass: 40},
  {size: 1000, mass: 60},
  {size: 700, mass: 40},
  {size: 500, mass: 40},
]

## A plasmid of 5,200 base pairs cut three ways.
let digests: Fragment[][] = [
  [{size: 5200, mass: 90}],
  [{size: 3450, mass: 60}, {size: 1750, mass: 30}],
  [{size: 3450, mass: 60}, {size: 1180, mass: 20}, {size: 570, mass: 10}],
]

let pixel: num[mm] = 0.2

## How far a fragment runs, which falls with the logarithm of its size.
fn row(size: num) -> num => (118 - 26 * math.log10(size)) / 0.2

## The light along a lane. Each band is a Gaussian whose area is its mass.
fn track(lane: Fragment[]) -> num[] {
  let glow = fn(f: Fragment, y: num) => 25 * f.mass * math.exp(-((y - row(f.size)) / 2.6) ** 2 / 2)
  return range(300).map(fn(y: num) => lane.sum_by(fn(f: Fragment) => glow(f, y)))
}

## Four lanes on a background that rises down the gel, with a camera's noise.
fn photograph() -> imaging.Grey[num[mm]] {
  let tracks = [track(ladder)]
  digests.map(fn(d: Fragment[]) => tracks.push(track(d)))
  let gel = imaging.draw(200, 300, fn(x: num, y: num) {
    let lane = floor(x / 50)
    let off = abs(x - 50 * lane - 25)
    return 300 + 0.8 * y + tracks[lane][y] / (1 + math.exp((off - 14) * 2))
  })
  return gel.scaled(pixel).shot_noise().noise(5)
}

type Band = {
  lane: num,
  size: num,
  low: num,
  high: num,
  mass: num,
}

## The bands of every lane after the ladder, with a 95% interval on each size.
## The interval is for a band as bright as the ladder's. A fainter one is harder
## to place, so its size is less sure than that.
fn read_gel(gel: imaging.Grey[num[mm]]) -> Band[] {
  let across = imaging.across(gel.gaussian(0.8 as num[mm])).value
  let lanes = imaging.peaks(across, prominence: 20, apart: 30)
  let half = 2 as num[mm]
  # A lane is flat across the middle, so its highest column could be anywhere
  # along that. Half way between its sides is steadier.
  let bands = ((lanes.left + lanes.right) / 2).list().map(fn(x: num) {
    let middle = x * pixel
    return imaging.bands(gel.down(from: middle - half, to: middle + half), prominence: 60)
  })
  let known = bands[0]
  if len(known) != len(ladder) {
    fail("the ladder has ${len(ladder)} bands and the gel shows ${len(known)}")
  }
  let model = stats.ols(ladder.map(fn(f: Fragment) => math.log10(f.size)), {at: (known.at as Column[num]).list()})
  let light = (known.amount as Column[num]).sum() / ladder.sum_by(fn(f: Fragment) => f.mass)
  let out: Band[] = []
  for lane in range(1, len(bands)) {
    let found = bands[lane]
    let sizes = stats.predict(model, {at: (found.at as Column[num]).list()}, single: true)
    for i in range(len(found)) {
      out.push({
        lane: lane,
        size: 10 ** sizes.value[i],
        low: 10 ** sizes.low[i],
        high: 10 ** sizes.high[i],
        mass: found.amount[i] as num / light,
      })
    }
  }
  return out
}

fn main() {
  seed(2)
  let gel = photograph()
  print("lane     size   95% interval      mass     drawn")
  let truth = digests.flatten()
  let found = read_gel(gel)
  for i in range(len(found)) {
    let b = found[i]
    let size = "${round(b.size)} bp".pad_start(9)
    let interval = "${round(b.low)} to ${round(b.high)}".pad_start(14)
    print("  ${b.lane} ${size} ${interval} ${"${round(b.mass, 1)} ng".pad_start(9)}   ${truth[i].size} bp, ${truth[i].mass} ng")
  }
  for path in sys.args() {
    gel.picture().save(path)
  }
}

test "sizes come back within a hundredth and masses within a tenth" {
  seed(2)
  let truth = digests.flatten()
  let found = read_gel(photograph())
  assert len(found) == len(truth)
  for i in range(len(truth)) {
    assert found[i].size / truth[i].size near 1 within 0.01
    assert found[i].mass / truth[i].mass near 1 within 0.1
  }
}

test "the pieces of a digest add up to the plasmid" {
  seed(2)
  let pieces = read_gel(photograph()).filter(fn(b: Band) => b.lane == 3)
  assert pieces.sum_by(fn(b: Band) => b.size) near 5200 within 100
}
