# Can the species of an iris be told from four measurements? Two components
# hold nearly all of the variation, and clusters are found without the names.
# Run: monty run demos/science/irises.mt

use "plot"
use "stats"

type Iris = {
  species: str,
  sepal_length: num,
  sepal_width: num,
  petal_length: num,
  petal_width: num,
}

let measured = ["sepal_length", "sepal_width", "petal_length", "petal_width"]

# Centimetres. The first five flowers of each species in Anderson's data, as
# printed by Fisher (1936).
let flowers: Table[Iris] = Table({species: ["setosa", "versicolor", "virginica"].flat_map(fn(s: str) => range(5).map(fn(_: num) => s)), sepal_length: [5.1, 4.9, 4.7, 4.6, 5, 7, 6.4, 6.9, 5.5, 6.5, 6.3, 5.8, 7.1, 6.3, 6.5], sepal_width: [3.5, 3, 3.2, 3.1, 3.6, 3.2, 3.2, 3.1, 2.3, 2.8, 3.3, 2.7, 3, 2.9, 3], petal_length: [1.4, 1.4, 1.3, 1.5, 1.4, 4.7, 4.5, 4.9, 4, 4.6, 6, 5.1, 5.9, 5.6, 5.8], petal_width: [0.2, 0.2, 0.2, 0.2, 0.2, 1.4, 1.5, 1.5, 1.3, 1.5, 2.5, 1.9, 2.1, 1.8, 2.2]})

fn main() {
  let found = stats.pca(flowers, using: measured)
  print("two components hold ${round((found.explained[0] + found.explained[1]) * 100, 1)}% of the variance")
  for i in range(len(measured)) {
    print("  ${found.columns[i].pad_end(13)} ${round(found.loadings[i][0], 2)}")
  }
  let across = found.scores.map(fn(row: num[]) => row[0])
  let up = found.scores.map(fn(row: num[]) => row[1])
  print(plot.scatter(across, up, by: flowers.species.list(), x_label: "first component", y_label: "second"))

  let groups = stats.kmeans(flowers, 3, using: measured).labels
  for k in range(3) {
    let names = flowers[Column(groups) == k].species.list()
    print("cluster ${k + 1}:", names.tally().map(fn(t) => "${t.count} ${t.value}").join(", "))
  }
}

test "setosa stands alone" {
  let groups = Column(stats.kmeans(flowers, 2, using: measured).labels)
  assert (groups[flowers.species == "setosa"] == groups[0]).all()
  assert not (groups[flowers.species != "setosa"] == groups[0]).any()
}

test "the petals carry the first component" {
  let found = stats.pca(flowers, using: measured)
  assert found.explained[0] > 0.9
  assert abs(found.loadings[2][0]) > abs(found.loadings[1][0])
}
