# Whether each gene was sequenced deeply enough to trust. The depth over every
# target, the share of it that can be called, and the stretches too thin.
# Run: monty run demos/genomes/coverage.mt

use "bio"
use "./data.mt"

type Report = {
  name: str,
  bases: num,
  mean_depth: num,
  lowest: num,
  callable: num,
  gaps: bio.Region[],
}

type Layer = {
  chrom: str,
  start: num,
  end: num,
  depth: num,
}

## How one target is covered by stretches of even depth. A base is callable at
## a depth of [enough].
fn one(target: bio.Bed, layers: Layer[], enough: num) -> Report {
  let size = target.end - target.start
  let hits = bio.intervals(layers).overlaps(target.chrom, target.start, target.end)
  let own = hits.map(fn(i) => layers[i])
  let shared = fn(d: Layer) => min(d.end, target.end) - max(d.start, target.start)
  let deep = bio.intervals(layers.filter(fn(d) => d.depth >= enough))
  let thin = bio.intervals([target]).subtract(deep)
  # Single callable bases inside a thin stretch do not make two stretches.
  let gaps = bio.intervals(thin).merge(gap: 5)
  let depth = own.sum_by(fn(d) => d.depth * shared(d)) / size
  let lowest = if own.sum_by(shared) < size { 0 } else { own.map(fn(d) => d.depth).min() ?? 0 }
  let callable = 1 - gaps.sum_by(fn(g) => g.end - g.start) / size
  let name = target.name ?? target.chrom
  return {name: name, bases: size, mean_depth: depth, lowest: lowest, callable: callable, gaps: gaps}
}

## How each target is covered by the aligned reads.
fn cover(targets: bio.Bed[], reads: Stream[bio.Aligned], enough: num) -> Report[] {
  let places = reads.map(fn(r) => r.place).collect().compact()
  let layers = bio.intervals(places).depth()
  return targets.map(fn(t) => one(t, layers, enough))
}

fn main() {
  let targets = bio.bed(data.path("targets.bed")).collect()
  print("target  bases  mean depth  lowest  at 20 or more")
  for r in cover(targets, bio.bam(data.path("aligned.sam")), 20) {
    let cells = [
      r.name.pad_end(7),
      "${r.bases}".pad_start(5),
      "${round(r.mean_depth, 1)}".pad_start(11),
      "${r.lowest}".pad_start(7),
      "${round(r.callable * 100, 1)}%".pad_start(14),
    ]
    print(cells.join(" "))
    for g in r.gaps.filter(fn(g) => g.end - g.start >= 10) {
      print("        under 20 reads at ${g.chrom}:${g.start}-${g.end}")
    }
  }
}

fn aligned(start: num, end: num) -> bio.Aligned {
  let place: bio.Place = {chrom: "c", start: start, end: end, strand: "+"}
  let empty = bio.dna("")
  let out: bio.Aligned = {name: "r", flag: 0, place: place, mapq: 60, cigar: "${end - start}M", mate: missing, insert: 0, seq: empty, quality: bio.quality(""), tags: ""}
  return out
}

test "two reads that overlap over the middle of a target" {
  let target: bio.Bed = {chrom: "c", start: 0, end: 24, name: "t", score: missing, strand: missing, rest: []}
  let r = cover([target], data.flow([aligned(0, 20), aligned(4, 24)]), 2)[0]
  # Four bases at one read, sixteen at two, four at one.
  assert r.mean_depth near 40 / 24
  assert r.lowest == 1
  assert r.callable near 16 / 24
  assert r.gaps.map(fn(g) => (g.start, g.end)) == [(0, 4), (20, 24)]
}

test "a target nothing covers is callable nowhere" {
  let target: bio.Bed = {chrom: "c", start: 0, end: 10, name: "t", score: missing, strand: missing, rest: []}
  let r = cover([target], data.flow([aligned(40, 50)]), 1)[0]
  assert (r.mean_depth, r.lowest, r.callable) == (0, 0, 0)
  assert r.gaps.map(fn(g) => (g.start, g.end)) == [(0, 10)]
}
