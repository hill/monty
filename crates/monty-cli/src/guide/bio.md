# Biology

DNA, RNA and protein are different types, so one cannot be passed for another. Positions count from zero and an end is not included.

```monty
use "bio"

let gene = bio.dna("ATGGCCAAATGGTAA")

test "from gene to protein" {
  assert bio.size(gene) == 15
  assert bio.gc(gene) == 0.4
  assert gene[:3] == bio.dna("ATG")
  assert bio.protein_text(bio.translate(gene, to_stop: true)) == "MAKW"
  assert bio.text(bio.reverse_complement(gene)) == "TTACCATTTGGCCAT"
}

test "a letter that is not DNA is refused" {
  assert fails {
    bio.dna("ACGU")
  }
}
```

Searches allow mismatches.

```monty
test "find a site" {
  let hits = bio.find(bio.dna("ACGTACCTACGA"), bio.dna("ACGT"), mismatches: 1)
  assert hits.map(fn(h) => h.start) == [0, 4, 8]
}

test "align two sequences" {
  let a = bio.align(bio.dna("ACGTACGT"), bio.dna("ACGTCGT"))
  assert a.gaps == 1
}
```

A genotype is a distribution. Calling it takes a confidence.

```monty
test "a call needs enough reads" {
  let deep = bio.genotype(bio.dna("AAAAAGGGGG"), range(10).map(fn(_: num) => 30), "A", "G")
  let shallow = bio.genotype(bio.dna("AAG"), [20, 20, 20], "A", "G")
  assert (deep == "het") @ 0.99
  assert not ((shallow == "het") @ 0.99)
}
```

`fasta`, `fastq`, `bam`, `vcf`, `bed` and `gff` are streams, so a file larger than memory is read a record at a time. Compressed files need nothing extra.

```monty
fn long_reads(path: str, least: num) -> num {
  let kept = 0
  for read in bio.fastq(path) {
    if bio.size(read.seq) >= least {
      kept = kept + 1
    }
  }
  return kept
}
```

`monty doc bio` lists the rest.
