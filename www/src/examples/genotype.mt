# How many reads settle a genotype? The reads are made up. Each letter is what
# a sequencer saw at one position, with a one in a thousand chance of error.

use "bio"

fn genotype(reads: str) -> Dist[bio.Genotype] {
  return bio.genotype(bio.dna(reads), reads.chars().map(fn(_: str) => 30), "A", "G")
}

for reads in ["AG", "AAG", "AAGAG", "AAGAGGAAGG"] {
  let call = genotype(reads)
  let settled = if (call == "het") @ 0.99 { "one copy of each" } else { "not settled" }
  print("${reads.pad_end(10)}  ${round(p(call == "het"), 3)}  ${settled}")
}
