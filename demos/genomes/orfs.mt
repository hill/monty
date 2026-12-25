# Looking for genes with no annotation to help. Every open reading frame too
# long to be chance, on both strands, against the genes that are really there.
# Run: monty run demos/genomes/orfs.mt

use "bio"
use "math"
use "./data.mt"

type Candidate = {
  chrom: str,
  start: num,
  end: num,
  name: str,
  strand: str,
  protein: bio.Protein,
}

## The length, in codons, that chance alone reaches in one genome of twenty.
## One codon in 64 starts a frame and three stop it.
fn long_enough(bases: num) -> num {
  let codons = 1
  while bases * 2 / 64 * math.pow(61 / 64, codons) > 0.05 {
    codons = codons + 1
  }
  return codons
}

fn candidate(chrom: str, orf: bio.Orf) -> Candidate {
  let name = "${chrom}:${orf.start}-${orf.end}"
  return {chrom: chrom, start: orf.start, end: orf.end, name: name, strand: orf.strand, protein: orf.protein}
}

fn candidates(path: str) -> Candidate[] {
  let entries = bio.fasta(path).collect()
  let least = long_enough(entries.sum_by(fn(e) => e.seq.size()))
  return entries.flat_map(fn(e) => e.seq.orfs(min: least).map(fn(o) => candidate(e.name, o)))
}

fn main() {
  let known = bio.gff(data.path("genes.gff3")).filter(fn(f) => f.kind == "CDS").collect()
  let exons = bio.intervals(known)
  let found = candidates(data.path("genome.fa"))
  print("open reading frames too long to be chance\n")
  for c in found {
    let hits = exons.overlaps(c.chrom, c.start, c.end)
    let gene = if len(hits) > 0 { known[hits[0]].attributes["Parent"] } else { "unknown" }
    let mass = round(c.protein.protein_mass() / 1000, 1)
    let pi = round(c.protein.isoelectric_point(), 1)
    let size = c.protein.protein_size()
    print("${c.name} ${c.strand}  ${size} aa, ${mass} kDa, pI ${pi}  ${gene}")
    print("  ${c.protein.protein_text()[0:50]}...")
  }
  for t in bio.transcripts(known) {
    if len(t.coding) > 1 {
      print("\n${t.id} is in ${len(t.coding)} exons, so no single frame holds it")
    }
  }
}

test "the gene in one piece is found to the base" {
  let synC = candidates(data.path("genome.fa")).filter(fn(c) => c.chrom == "chr2")
  assert synC.map(fn(c) => (c.start, c.end, c.strand)) == [(600, 1200, "+")]
}

test "a longer genome asks for a longer frame" {
  assert long_enough(9000) > 100
  assert long_enough(3e9) > long_enough(9000)
}
