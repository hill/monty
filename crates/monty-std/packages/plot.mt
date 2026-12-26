# Charts as SVG, interactive HTML or text in a terminal.
#
#     use "plot"
#     let chart = plot.scatter(mass, height, title: "Mass against height")
#     chart.save("mass.svg")
#     chart.interactive().save("mass.html")
#     print(chart.text())
#
# A chart is a value. [over] lays one on another and [rule] draws a reference
# line, and both give back a new chart. The colours suit a light page and a
# dark one, from one file. Numbers come as a list or a column.

## A chart, which displays as its text.
native type Plot

## A point for each pair. [by] names the group of each point and gives every
## group a colour, up to 8 of them.
native fn scatter[X: nums, Y: nums](x: X, y: Y, by: str[] = [], title: str = "", x_label: str = "", y_label: str = "") -> Plot

## A line through the points in order of x. `steps: true` holds each value
## until the next, which a survival curve wants.
native fn line[X: nums, Y: nums](x: X, y: Y, by: str[] = [], title: str = "", x_label: str = "", y_label: str = "", steps: bool = false) -> Plot

## A shaded band between two edges, to lay under a line.
native fn band[X: nums, L: nums, H: nums](x: X, low: L, high: H, title: str = "", x_label: str = "", y_label: str = "") -> Plot

## How a sample is spread. The bins are Freedman and Diaconis's unless their
## number is given.
native fn histogram[X: nums](xs: X, bins: num? = missing, title: str = "", x_label: str = "", y_label: str = "count") -> Plot

## A bar for each label, with an interval on each when [low] and [high] are
## given.
native fn bar(labels: str[], values: num[], low: num[] = [], high: num[] = [], title: str = "", x_label: str = "", y_label: str = "") -> Plot

## The median, the middle half and Tukey's whiskers of each group, with the
## groups given by name.
##
##     plot.box({control: a, treated: b})
native fn box[G](groups: G, title: str = "", x_label: str = "", y_label: str = "") -> Plot

## A coloured cell for each entry. Values on both sides of 0 take two hues
## that meet at 0. The rows are a list of lists, a `linalg.Matrix` or a table,
## whose own names label the columns. [using] picks columns of a table.
native fn heatmap[R](rows: R, row_names: str[] = [], column_names: str[] = [], title: str = "", using: str[] = []) -> Plot

## Effects against the strength of their evidence. A point counts as up or
## down when its p-value is at most [alpha] and its effect is at least
## [cutoff]. The strongest of the named ones are labelled.
native fn volcano[E: nums, P: nums](effects: E, ps: P, names: str[] = [], alpha: num = 0.05, cutoff: num = 1, title: str = "", x_label: str = "log2 fold change", y_label: str = "-log10 p") -> Plot

## The evidence along a genome. The line is at [threshold], and the default is
## the usual one for a genome-wide scan.
native fn manhattan(chromosomes: str[], positions: num[], ps: num[], names: str[] = [], threshold: num = 5e-8, title: str = "") -> Plot

## One chart laid on another, sharing the axes of both. The first is
## underneath.
native fn over(under: Plot, top: Plot) -> Plot

## A dashed reference line up from x, across at y, or both.
native fn rule(chart: Plot, x: num? = missing, y: num? = missing, label: str = "") -> Plot

## The chart as the text of an SVG file.
native fn svg(chart: Plot) -> str

## The chart in characters.
native fn text(chart: Plot) -> str

## Return a copy that saves as a standalone, interactive HTML page.
## The page embeds the plotted values. It works offline with no server.
native fn interactive(chart: Plot) -> Plot

native fn _is_interactive(chart: Plot) -> bool

## A standalone page as a string, for embedding or serving.
native fn html(chart: Plot) -> str

## Write a chart to .svg, or an interactive chart to .html.
fn save(chart: Plot, path: str) {
  if _is_interactive(chart) {
    if not path.ends_with(".html") {
      fail("an interactive chart needs a .html file, got '${path}'")
    }
    Fs.write(path, html(chart))
  } else {
    if not path.ends_with(".svg") {
      fail("use chart.interactive().save(path) for HTML or give the chart a .svg file, got '${path}'")
    }
    Fs.write(path, svg(chart))
  }
}

test "interactive export keeps the original chart" {
  let chart = line([1, 2], [3, 4])
  let page = chart.interactive()
  assert not _is_interactive(chart)
  assert _is_interactive(page)
  assert page.svg() == chart.svg()
  assert page.html().starts_with("<!doctype html>")
  assert fails {
    page.save("chart.svg")
  }
}

test "every chart draws" for chart in [
  scatter([1, 2, 3], [2, 4, 5], by: ["a", "b", "a"]),
  line([1, 2, 3], [2, 4, 5], steps: true),
  histogram([1, 2, 2, 3, 3, 3]),
  bar(["a", "b"], [1, -2]),
  box({control: [1, 2, 3, 9], treated: [2, 3, 4]}),
  heatmap([[1, 2], [3, -4]], row_names: ["x", "y"]),
  volcano([-2, 0.1, 3], [0.001, 0.8, 0.0001], names: ["A", "B", "C"]),
  manhattan(["1", "2", "X"], [100, 200, 50], [0.1, 1e-9, 0.02]),
] {
  assert svg(chart).starts_with("<svg")
  assert len(text(chart)) > 0
}

test "a fit lies over its points" {
  let chart = scatter([1, 2, 3], [2, 4, 5]).over(line([1, 3], [2, 5])).rule(y: 3, label: "limit")
  assert chart.svg().contains("limit")
}

test "a column draws as its list does" {
  let t = Table({x: [1, 2, 3], y: [2, 4, 5]})
  assert scatter(t.x, t.y) == scatter([1, 2, 3], [2, 4, 5])
  assert histogram(t.y) == histogram([2, 4, 5])
}

test "charts are equal when they draw the same" {
  assert histogram([1, 2, 2]) == histogram([1, 2, 2])
  assert histogram([1, 2, 2]) != histogram([1, 2, 3])
}

test "a table labels a heatmap" {
  let t = Table([{name: "a", x: 1, y: 2}, {name: "b", x: 3, y: 4}])
  assert heatmap(t, using: ["x", "y"], row_names: t.name.list()) == heatmap([[1, 2], [3, 4]], ["a", "b"], ["x", "y"])
}

test "text in a chart cannot end the markup" {
  assert not scatter([1], [1], title: "<script>").svg().contains("<script>")
}

test "a chart that cannot be drawn is refused" for bad in [
  fn() { scatter([1, 2], [1]) },
  fn() { histogram([]) },
  fn() { save(scatter([1], [1]), "chart.png") },
] {
  assert fails {
    bad()
  }
}
