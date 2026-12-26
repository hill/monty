# How much of one protein sits with another, from two fluorescence channels.
# Background that both cameras see makes everything look shared, and this shows
# by how much.
# Run: monty run demos/imaging/overlap.mt, with a .png for the two channels.
#
# The picture is synthetic. This file draws 40 red spots, of which 24 are also
# green, and 16 green spots alone.

use "imaging"
use "sys"

let pixel: num[um] = 0.1
let spots = 56

type Pair = {
  red: imaging.Grey[num[um]],
  green: imaging.Grey[num[um]],
}

fn in_red(i: num) -> bool => i < 40

fn in_green(i: num) -> bool => i >= 16

## One channel, with a spot on each place of a grid that it holds.
fn channel(holds: fn(num) -> bool, background: num) -> imaging.Grey[num[um]] {
  let g = imaging.blank(320, 280).scaled(pixel)
  for i in range(spots) {
    if holds(i) {
      # Steps of 13 scatter the shared spots over the grid.
      let place = i * 13 % spots
      let x = (2 + 4 * (place % 8)) as num[um]
      let y = (2 + 4 * floor(place / 8)) as num[um]
      g = g.disc(x, y, 0.5 as num[um], 900)
    }
  }
  return g.gaussian(0.15 as num[um]).linear(1, background).shot_noise()
}

fn photograph() -> Pair => {red: channel(in_red, 150), green: channel(in_green, 250)}

type Overlap = {
  pearson: num,
  red_with_green: num,
  green_with_red: num,
}

## Straight off the camera.
fn raw(p: Pair) -> Overlap {
  let m = imaging.manders(p.red, p.green)
  return {pearson: p.red.pearson(p.green), red_with_green: m.first, green_with_red: m.second}
}

## With the background taken off, and only what is above a threshold counted.
fn corrected(p: Pair) -> Overlap {
  let red = p.red.subtract(p.red.background(1 as num[um], by: "median"))
  let green = p.green.subtract(p.green.background(1 as num[um], by: "median"))
  let m = imaging.manders(red, green, above_a: red.otsu(), above_b: green.otsu())
  return {pearson: red.pearson(green), red_with_green: m.first, green_with_red: m.second}
}

fn main() {
  seed(1)
  let p = photograph()
  print("                  pearson   red with green   green with red")
  let show = fn(name: str, o: Overlap) => print(
    name.pad_end(17),
    [o.pearson, o.red_with_green, o.green_with_red].map(fn(n: num) => "${round(n, 2)}".pad_start(8)).join("       "),
  )
  show("off the camera", raw(p))
  show("corrected", corrected(p))
  print("drawn: 24 of 40 red spots are green, and 24 of 40 green spots are red, which is 0.6")
  for path in sys.args() {
    imaging.composite(red: p.red, green: p.green).save(path)
  }
}

test "the background makes everything look shared" {
  seed(1)
  let o = raw(photograph())
  assert o.red_with_green > 0.99 and o.green_with_red > 0.99
}

test "taking it off gives back the share that was drawn" {
  seed(1)
  let o = corrected(photograph())
  assert o.red_with_green near 0.6 within 0.03
  assert o.green_with_red near 0.6 within 0.03
}
