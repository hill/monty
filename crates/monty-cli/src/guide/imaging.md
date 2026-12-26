# Imaging

`imaging` measures what is in a scientific image, with no model involved. An image starts with no scale, and lengths are then plain numbers of pixels.

```monty
use "imaging"

let raw = imaging.blank(80, 60).disc(25, 30, 12, 200).disc(46, 30, 12, 200)

test "touching objects come apart" {
  assert raw.above(100).label().count == 1
  assert raw.above(100).split().count == 2
}
```

`scaled` says how big a pixel is. Every length after that takes and gives that unit, and a bare number is refused.

```monty
let cells = raw.scaled(0.5 as num[um])

test "measure in micrometres" {
  let found = cells.above(cells.gaussian(1 as num[um]).otsu()).split().measure(cells)
  let area: num[um^2] = found.area[0]
  assert area as num near 110 within 4
  assert found.mean[0] == 200
}
```

`imaging.open("cells.tif", page: 3)` reads PNG and TIFF of up to 64 bits without changing a value. `imaging.pixel_size` gives the scale a TIFF states.

A filter on the table goes back to the objects by their labels. Draw them to check by eye.

```monty
test "keep the round ones" {
  let objects = cells.above(100).split()
  let round = objects.shapes().filter(fn(o) => o.circularity > 0.8)
  assert objects.keep(round.label).count == 2
}

fn check(path: str) {
  cells.above(100).split().overlay(cells.picture()).save(path)
}
```

A count depends on its threshold. Give the threshold as a distribution, and the count is one too.

```monty
test "how sure is the count" {
  let faint = imaging.blank(60, 20).disc(10, 10, 4, 100).disc(30, 10, 4, 60)
  let n = faint.count_above(30 to 45)
  assert (n == 2) @ 0.95
  assert faint.sweep([30, 80]).count.list() == [2, 1]
}
```

`imaging.bands` and `imaging.peaks` take a profile or a list, so they are called by the package's name.

```monty
test "a lane of a gel" {
  let gel = imaging.draw(20, 60, fn(x: num, y: num) => 90 / (1 + (y - 20) ** 2) + 30 / (1 + (y - 45) ** 2))
  let found = imaging.bands(gel.down(), prominence: 5)
  assert found.amount[0] / found.amount[1] near 3 within 0.1
}
```

`monty doc imaging` lists the rest.
