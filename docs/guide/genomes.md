---
title: Genomes
summary: Sequences with types, files read a record at a time, and genotypes that stay uncertain.
order: 6.7
---

`use "bio"` reads the files a sequencer and its tools write, and does the usual
work on them.

## Sequences

DNA, RNA and protein are different types, so one cannot be passed for another.
Positions count from zero and an end is not included.

```monty
use "bio"

let gene = bio.dna("ATGGCCAAATGGTAA")

print(gene.size(), gene.gc())
print(gene.reverse_complement().text(), gene[:3], gene[-3:])
print(gene.translate(to_stop: true).protein_text())
```

```text
15 0.4
TTACCATTTGGCCAT ATG TAA
MAKW
```

A letter outside the alphabet stops the program where the sequence was made.

```monty-error
use "bio"

bio.dna("ACGU")
```

```text
error (line 3): 'U' at position 3 is not a DNA base
  try: bio.rna reads a sequence written with U
```

`find` allows mismatches and `align` allows gaps.

```monty
use "bio"

let hits = bio.dna("ACGTACCTACGA").find(bio.dna("ACGT"), mismatches: 1)
print(hits.map(fn(h) => h.start))
print(bio.show(bio.align(bio.dna("ACGTACGT"), bio.dna("ACGTCGT"))))
```

```text
[0, 4, 8]
0 ACGTACGT 8
  |||| |||
0 ACGT-CGT 7
```

## Files

`fasta`, `fastq`, `bam`, `vcf`, `bed` and `gff` are streams, so a file larger
than memory is read a record at a time. A compressed file needs nothing extra.
The files on this page are synthetic, and live in `examples/data/bio`.

```monty
use "bio"

let kept = 0
let seen = 0
for read in bio.fastq("examples/data/bio/reads.fastq.gz") {
  seen = seen + 1
  if read.quality.expected_errors() < 0.1 {
    kept = kept + 1
  }
}
print("${kept} of ${seen} reads have under 0.1 errors expected")
```

```text
314 of 2700 reads have under 0.1 errors expected
```

A genome is opened once and read at any position.

```monty
use "bio"

let genome = bio.genome("examples/data/bio/genome.fa")
for c in genome.contigs() {
  print(c.name, c.length)
}
print(genome.fetch("chr2", 600, 612).text())
```

```text
chr1 6000
chr2 3000
ATGGGTCTCGAG
```

## A genotype is a guess with a stated error

A sequencer reports how sure it is of every letter. `genotype` carries that
through, so its answer is a `Dist`, and the checker refuses an `if` on one until
the program says how sure it has to be.

```monty
use "bio"

fn settled(letters: str) -> bool {
  let scores = letters.chars().map(fn(_: str) => 30)
  let call = bio.genotype(bio.dna(letters), scores, "A", "G")
  return (call == "het") @ 0.99
}

print("three reads:", settled("AAG"))
print("ten reads:  ", settled("AAGAGGAAGG"))
```

```text
three reads: false
ten reads:   true
```

`call_variants` does this at every position of a set of aligned reads.

```monty
use "bio"

let reads = "examples/data/bio/aligned.sam"
for call in bio.call_variants(reads, "examples/data/bio/genome.fa").take(3) {
  let copies = if (call.genotype == "het") @ 0.99 { "one copy" } else { "not one copy" }
  print("${call.chrom}:${call.start} ${call.ref}>${call.alt}, ${call.depth} reads, ${copies}")
}
```

```text
chr1:610 T>G, 33 reads, one copy
chr1:950 A>G, 27 reads, one copy
chr1:2200 T>C, 30 reads, not one copy
```

## Which genes changed

`differential` compares counts between two sets of samples. It corrects for how
deeply each was sequenced and for asking about many genes at once.

```monty
use "bio"

# Made-up counts. Only the second gene was changed.
let counts = bio.counts(
  ["gene1", "gene2", "gene3", "gene4"],
  ["c1", "c2", "c3", "t1", "t2", "t3"],
  [
    [510, 480, 530, 495, 520, 505],
    [40, 35, 48, 390, 420, 365],
    [900, 950, 870, 910, 940, 880],
    [210, 190, 220, 205, 200, 215],
  ],
)

for g in bio.differential(counts, ["c1", "c2", "c3"], ["t1", "t2", "t3"]) {
  if (g.adjusted ?? 1) < 0.01 {
    print("${g.gene}: log2 fold ${round(g.log2_fold, 1)}")
  }
}
```

```text
gene2: log2 fold 3.2
```

The [package page](/packages/bio) covers k-mers, intervals, read mapping,
multiple alignment and trees.
