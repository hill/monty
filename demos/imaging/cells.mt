# Counts and sizes cells in a micrograph, and says how much the count owes to
# the threshold.
# Run: monty run demos/imaging/cells.mt, with a .png to draw the outlines to.
#
# The picture is synthetic. This file draws it, so the right answer is known.

use "imaging"
use "sys"

type Cell = {
  x: num[um],
  y: num[um],
  across: num[um],
  down: num[um],
  turn: num[deg],
  light: num,
}

let pixel: num[um] = 0.325

## A cell in each place of a grid, moved a little, with a second one against
## every fifth.
fn colony() -> Cell[] {
  let some = fn(low: num, high: num) => low + (high - low) * Random.next()
  let out: Cell[] = []
  for i in range(30) {
    let x = 14 + 25 * (i % 6) + some(-3, 3)
    let y = 14 + 25 * floor(i / 6) + some(-3, 3)
    let across = some(4.5, 6)
    out.push({
      x: x as num[um],
      y: y as num[um],
      across: across as num[um],
      down: some(3.8, 4.5) as num[um],
      turn: some(-20, 20) as num[deg],
      light: some(500, 1100),
    })
    if i % 5 == 0 {
      out.push({
        x: (x + across + 3.4) as num[um],
        y: y as num[um],
        across: 4 as num[um],
        down: 4 as num[um],
        turn: 0,
        light: some(500, 1100),
      })
    }
  }
  return out
}

## What a camera would record: blur from the lens, light that is brighter in
## the middle, the noise of counting photons, and the noise of reading them.
fn photograph(cells: Cell[]) -> imaging.Grey[num[um]] {
  let field = imaging.blank(500, 420).scaled(pixel)
  for c in cells {
    field = field.ellipse(c.x, c.y, c.across, c.down, c.light, turn: c.turn)
  }
  let glow = imaging.draw(500, 420, fn(x: num, y: num) => 300 - ((x - 250) ** 2 + (y - 210) ** 2) / 800)
  return field.gaussian(0.4 as num[um]).add(glow.scaled(pixel)).shot_noise().noise(8)
}

type Found = {
  flat: imaging.Grey[num[um]],
  cut: num,
  cells: imaging.Labels[num[um]],
}

fn find(photo: imaging.Grey[num[um]]) -> Found {
  let smooth = photo.gaussian(0.5 as num[um])
  let light = smooth.background(9 as num[um])
  let cut = smooth.subtract(light).otsu()
  let cells = smooth.subtract(light).above(cut).fill_holes().split().without_small(10 as num[um^2])
  return {flat: photo.subtract(light), cut: cut, cells: cells}
}

fn area(c: Cell) -> num[um^2] => 3.14159265 * c.across * c.down

fn main() {
  seed(4)
  let truth = colony()
  let photo = photograph(truth)
  let found = find(photo)
  let table = found.cells.measure(found.flat)
  print("drawn ${len(truth)}, found ${len(table)}")

  let real = Column(truth.map(area)).mean()
  print("mean area drawn ${round(real as num, 1)} um2, measured ${round(table.area.mean() as num, 1)} um2")
  print("cells at the edge:", table.touches_edge.count())

  print("\nthreshold  objects  area (um2)")
  let limits = [0.1, 0.25, 0.5, 1, 1.5, 2, 2.5].map(fn(k: num) => k * found.cut)
  for step in found.flat.gaussian(0.5 as num[um]).sweep(limits, least: 10 as num[um^2]) {
    let shown = [round(step.threshold), step.count, round(step.area as num)]
    print(shown.map(fn(n: num) => "${n}".pad_start(9)).join(""))
  }
  # Splitting joins the count back to the cells, so ask it at every threshold.
  let smooth = found.flat.gaussian(0.5 as num[um])
  let counts = limits.map(fn(t: num) => smooth.above(t).split().without_small(10 as num[um^2]).count)
  print("cells after splitting, at the same thresholds:", counts)

  for path in sys.args() {
    found.cells.overlay(photo.picture()).save(path)
  }
}

test "every cell is found once, near where it was drawn" {
  seed(4)
  let truth = colony()
  let cells = find(photograph(truth)).cells.shapes()
  assert len(cells) == len(truth)
  for c in truth {
    let near_it = cells.filter(fn(o) => (o.x - c.x) ** 2 + (o.y - c.y) ** 2 < 1.5 as num[um^2])
    assert len(near_it) == 1
  }
}

test "the area comes back within a twentieth" {
  seed(4)
  let truth = colony()
  let table = find(photograph(truth)).cells.shapes()
  assert table.area.sum() / Column(truth.map(area)).sum() near 1 within 0.05
}

test "without splitting, cells that touch count once" {
  seed(4)
  let truth = colony()
  let found = find(photograph(truth))
  assert found.cells.mask().label().count == len(truth) - 6
}
