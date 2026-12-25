# The size of a genome nobody has assembled. Every stretch of it turns up once
# per layer of reads, so the counts of short words give the size away.
# Run: monty run demos/genomes/genome_size.mt

use "bio"
use "math"
use "plot"
use "./data.mt"

type Estimate = {
  depth: num,
  size: num,
  error_rate: num,
}

## The first count at which the spectrum stops falling. Words rarer than this
## come from sequencing errors.
fn valley(spectrum: num[]) -> num {
  for i in range(len(spectrum) - 1) {
    if spectrum[i + 1] >= spectrum[i] {
      return i
    }
  }
  return fail("the reads are too shallow to tell errors from the genome")
}

## Size and depth from the k-mer spectrum, whose entry i counts the words seen
## i + 1 times.
fn estimate(spectrum: num[], k: num) -> Estimate {
  let cut = valley(spectrum)
  let words = 0
  let seen = 0
  for i in range(cut, len(spectrum)) {
    words = words + spectrum[i]
    seen = seen + spectrum[i] * (i + 1)
  }
  let errors = 0
  for i in range(cut) {
    errors = errors + spectrum[i] * (i + 1)
  }
  # A word survives only if none of its k bases was misread.
  let intact = seen / (seen + errors)
  return {depth: seen / words, size: words, error_rate: 1 - math.pow(intact, 1 / k)}
}

fn main() {
  let k = 21
  let counts = bio.count_file_kmers(data.path("reads.fastq.gz"), k)
  let spectrum = counts.spectrum(60)
  let e = estimate(spectrum, k)
  print("${counts.total()} words of ${k} bases, ${counts.distinct()} of them different")
  print("genome size    ${round(e.size)} bases")
  print("word depth     ${round(e.depth, 1)}")
  print("misread bases  ${round(e.error_rate * 100, 3)}%\n")
  let cut = valley(spectrum)
  let times = range(cut + 1, len(spectrum) + 1)
  print(plot.line(times, spectrum[cut:], x_label: "times seen", y_label: "words"))
}

test "a clean genome of 1000 words at depth 10" {
  let spectrum = range(20).map(fn(i) => if i == 9 { 1000 } else { 0 })
  spectrum[0] = 50
  let e = estimate(spectrum, 21)
  assert e.size == 1000
  assert e.depth == 10
}

test "the sample genome is 9000 bases, and each variant adds a few words" {
  let counts = bio.count_file_kmers(data.path("reads.fastq.gz"), 21)
  assert estimate(counts.spectrum(60), 21).size near 9000 within 300
}
