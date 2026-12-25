# Quality control before anything else. Where the reads go bad, how much a trim
# saves, and which reads are not worth keeping.
# Run: monty run demos/genomes/quality.mt [kept.fastq.gz]

use "bio"
use "math"
use "plot"
use "./data.mt"

## The chance of a wrong base at each position, averaged over the reads.
fn error_by_position(reads: bio.Read[]) -> num[] {
  let sums: num[] = []
  let counts: num[] = []
  for r in reads {
    let scores = r.quality.scores()
    for i in range(len(scores)) {
      if i == len(sums) {
        sums.push(0)
        counts.push(0)
      }
      sums[i] = sums[i] + math.pow(10, -scores[i] / 10)
      counts[i] = counts[i] + 1
    }
  }
  return range(len(sums)).map(fn(i) => sums[i] / counts[i])
}

## The reads worth keeping: cut where the tail turns poor, then dropped if
## they are short or likely to hold more than [errors] mistakes.
fn clean(reads: Stream[bio.Read], cutoff: num, errors: num, shortest: num) -> Stream[bio.Read] {
  let trimmed = reads.map(fn(r) => r.trim(0, r.quality.trim_point(cutoff)))
  return trimmed.filter(fn(r) => r.seq.size() >= shortest and r.quality.expected_errors() <= errors)
}

fn main() {
  let source = data.path("reads.fastq.gz")
  let reads = bio.fastq(source).collect()
  let bases = reads.sum_by(fn(r) => r.seq.size())
  let wrong = reads.sum_by(fn(r) => r.quality.expected_errors())
  print("${len(reads)} reads, ${bases} bases, about ${round(wrong)} of them wrong\n")

  let errors = error_by_position(reads)
  let chart = plot.line(range(len(errors)), errors.map(fn(e) => e * 100), x_label: "position in read", y_label: "% wrong")
  print(chart)

  let path = data.report("kept.fastq.gz")
  let kept = clean(bio.fastq(source), 30, 0.1, 80) |> bio.save_fastq(path)
  let left = bio.fastq(path).collect().sum_by(fn(r) => r.quality.expected_errors())
  print("\nkept ${kept} reads with about ${round(left)} wrong bases in ${path}")
}

fn read(letters: str, scores: str) -> bio.Read {
  return {name: "r", description: "", seq: bio.dna(letters), quality: bio.quality(scores)}
}

test "errors are averaged where reads differ in length" {
  # The scores are 20 and 10, then 20 alone.
  let errors = error_by_position([read("AC", "55"), read("A", "+")])
  assert errors[0] near 0.055
  assert errors[1] near 0.01
}

test "a poor tail goes and a poor read goes with it" {
  let reads = [read("ACGTACGT", "IIIIII##"), read("ACGTACGT", "########")]
  let kept = clean(data.flow(reads), 20, 0.1, 4).collect()
  assert kept.map(fn(r) => r.seq.text()) == ["ACGTAC"]
}
