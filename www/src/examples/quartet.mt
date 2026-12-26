# Four sets of points with the same mean, the same spread and the same line
# through them. Anscombe, The American Statistician 27 (1973).

use "plot"
use "stats"

let x = [10, 8, 13, 9, 11, 14, 6, 4, 12, 7, 5]
let sets = [
  {name: "one", x: x, y: [8.04, 6.95, 7.58, 8.81, 8.33, 9.96, 7.24, 4.26, 10.84, 4.82, 5.68]},
  {name: "two", x: x, y: [9.14, 8.14, 8.74, 8.77, 9.26, 8.1, 6.13, 3.1, 9.13, 7.26, 4.74]},
  {name: "three", x: x, y: [7.46, 6.77, 12.74, 7.11, 7.81, 8.84, 6.08, 5.39, 8.15, 6.42, 5.73]},
  {name: "four", x: [8, 8, 8, 8, 8, 8, 8, 19, 8, 8, 8], y: [6.58, 5.76, 7.71, 8.84, 8.47, 7.04, 5.25, 12.5, 5.56, 7.91, 6.89]},
]

Table(sets.map(fn(s) => {
  set: s.name,
  mean: round(stats.mean(s.y), 2),
  sd: round(stats.sd(s.y), 2),
  slope: round(stats.ols(s.y, {x: s.x}).terms[1].estimate, 2),
  r: round(stats.cor(s.x, s.y), 2),
}))

# The numbers can't tell them apart, and a picture can. Change the 1 to see
# the others.
plot.scatter(sets[1].x, sets[1].y, title: "set ${sets[1].name}")
