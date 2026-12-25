# From aligned reads to changed proteins. A genotype is a distribution, so the
# program has to say how sure it wants to be before it may act on one.
# Run: monty run demos/genomes/variants.mt

use "bio"
use "./data.mt"

type Finding = {
  site: str,
  change: str,
  genotype: str,
  gene: str,
  effect: str,
}

## The genotype the reads settle, or missing when they leave it open.
fn settled(call: bio.VariantCall) -> str? {
  if (call.genotype == "alt") @ 0.99 {
    return "both copies"
  }
  if (call.genotype == "het") @ 0.99 {
    return "one copy"
  }
  return missing
}

## Every settled variant, with what it does to a protein.
fn findings(reads: str, reference: str, annotation: str) -> Table[Finding] {
  let genome = bio.genome(reference)
  let genes = bio.transcripts(bio.gff(annotation).collect())
  let out: Table[Finding] = Table()
  for call in bio.call_variants(reads, reference) {
    let genotype = settled(call)
    if genotype != missing {
      let gene = "between genes"
      let effect = "-"
      for t in genes.filter(fn(t) => t.chrom == call.chrom) {
        let change = t.annotate(t.coding_sequence(genome), call.start, call.ref, call.alt)
        if change != missing {
          gene = t.gene ?? t.id
          effect = "${change.kind} ${change.protein}"
        }
      }
      let site = "${call.chrom}:${call.start}"
      let change = "${call.ref}>${call.alt}"
      out.push({site: site, change: change, genotype: genotype, gene: gene, effect: effect})
    }
  }
  return out
}

fn main() {
  let found = findings(data.path("aligned.sam"), data.path("genome.fa"), data.path("genes.gff3"))
  for f in found {
    print(f.site.pad_end(10), f.change, f.genotype.pad_end(12), f.gene.pad_end(14), f.effect)
  }
  let missense = found.filter(fn(f) => f.effect.starts_with("missense"))
  print("\n${len(found)} variants, ${len(missense)} of them change an amino acid")
}

test "every planted variant is found, with the right number of copies" {
  let truth = bio.vcf(data.path("truth.vcf")).collect()
  let found = findings(data.path("aligned.sam"), data.path("genome.fa"), data.path("genes.gff3"))
  assert found.site.list() == truth.map(fn(v) => "${v.chrom}:${v.start}")
  let copies = truth.map(fn(v) => if v.alt_copies()[0] == 2 { "both copies" } else { "one copy" })
  assert found.genotype.list() == copies
}

test "two reads are too few to settle a genotype" {
  let thin = bio.genotype(bio.dna("AG"), [30, 30], "A", "G")
  assert not ((thin == "het") @ 0.99)
  assert not ((thin == "alt") @ 0.99)
}
