# The exact layer. Nothing here calls a model, so nothing here is evidence:
# a pixel is a fact and an extent is a fact.

let chart = image("examples/chart.ppm")

print(chart, chart.width, chart.height)

# An index drops an axis. Two give a pixel, one gives a row or a column,
# and none gives a view.
print(chart[0, 0], chart[1, 0], chart[2, 0])
print(chart[0:4, 0])
print(chart[0, 0:4])

let corner = chart[2:5, 1:4]
print(corner, corner.width, corner.height, corner.x, corner.y)
print(corner.pixels())

# tally is hist() for exact values.
for {value, count} in chart.pixels().tally() {
  print(" ", value, count)
}

print(rgb(30, 30, 46), colour("#1e1e2e"), colour("#8a8895").luma)
print(colour("#1e1e2e") == rgb(30, 30, 46))
print(chart[0, 0] near colour("#e9e6f4") within 2)
print(chart near chart[0:8, 0:6] within 0)

# The luminance map that reads a rendered edge, which is the reason the
# layer exists.
for y in range(0, 6) {
  let row = chart[0:8, y].map(fn(c: Colour) -> str { return str(round(c.luma)).pad_start(4) })
  print(f"y={y}", row.join(""))
}
