# The genes that answer to a treatment, ranked by a fold change shrunk to what
# the counts can bear, with a volcano plot of the lot.
# Run: monty run demos/genomes/expression.mt [volcano.svg]

use "bio"
use "math"
use "plot"
use "./data.mt"

## Every gene, tested for a difference between two groups whose samples share
## a prefix.
fn compare(path: str, control: str, treated: str) -> bio.Expression[] {
  let counts = bio.read_counts(path)
  let group = fn(prefix: str) => counts.samples().filter(fn(s) => s.starts_with(prefix))
  return counts.differential(group(control), group(treated))
}

## The genes with a false discovery rate under 5%, the largest change first.
fn responders(genes: bio.Expression[]) -> bio.Expression[] {
  return genes.filter(fn(g) => g.adjusted ?? 1 < 0.05).sort(by: fn(g) => abs(g.shrunk), desc: true)
}

fn main() {
  let genes = compare(data.path("counts.tsv"), "control", "treated")
  let found = responders(genes)
  print("${len(found)} of ${len(genes)} genes respond at a 5% false discovery rate\n")
  print("gene    fold change   adjusted p")
  for g in found {
    let fold = math.exp(g.shrunk * math.log(2))
    print(g.gene.pad_end(8), "${round(fold, 2)}".pad_end(12), "${g.adjusted ?? 1}")
  }
  let tested = genes.filter(fn(g) => g.adjusted != missing)
  let folds = tested.map(fn(g) => g.log2_fold)
  let ps = tested.map(fn(g) => g.adjusted ?? 1)
  let chart = plot.volcano(folds, ps, names: tested.map(fn(g) => g.gene), title: "Treated against control")
  let path = data.report("volcano.svg")
  chart.save(path)
  print("\nwrote ${path}")
}

test "the eight genes that were changed are the eight that respond" {
  let found = responders(compare(data.path("counts.tsv"), "control", "treated"))
  assert Set(found.map(fn(g) => g.gene)) == Set(range(1, 9).map(fn(i) => "syn${i}"))
}

test "they moved the way they were made to" {
  for g in responders(compare(data.path("counts.tsv"), "control", "treated")) {
    let even = num(g.gene.replace("syn", "")) % 2 == 0
    assert g.shrunk > 0 == even
    assert abs(g.shrunk) near 2 within 0.7
  }
}
