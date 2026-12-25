# The Mandelbrot set in the terminal, drawn row by row as a stream.
# Run: monty run demos/language/mandelbrot.mt [width]

use "sys"

type Point = {
  re: num,
  im: num,
}

let shades = " .:-=+*#%@".chars()

## How many steps a point takes to run away, up to a limit.
fn escape(c: Point, limit: num) -> num {
  let re = 0
  let im = 0
  for step in range(limit) {
    if re ** 2 + im ** 2 > 4 {
      return step
    }
    let next = re ** 2 - im ** 2 + c.re
    im = 2 * re * im + c.im
    re = next
  }
  return limit
}

fn rows(width: num, limit: num = 60) -> Stream[str] {
  let height = floor(width / 2.6)
  for y in range(height) {
    yield range(width).map(fn(x) => escape({re: -2.1 + 2.8 * x / width, im: -1.2 + 2.4 * y / height}, limit)).map(fn(steps) => shades[floor((steps / limit) ** 0.5 * 9)]).join("")
  }
}

fn main() {
  let width = num(sys.args().first() ?? "78")
  for row in rows(width) {
    print(row)
  }
}

test "the origin never escapes and 2 does at once" {
  assert escape({re: 0, im: 0}, 50) == 50
  assert escape({re: 2, im: 2}, 50) == 1
}

test "the picture is as wide as it was asked to be" {
  assert rows(40).map(fn(r) => len(r)).collect().unique() == [40]
}
