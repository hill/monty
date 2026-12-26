---
title: Genomes
summary: Sequences with types, files read a record at a time, and genotypes that stay uncertain.
order: 6.7
---

The `bio` package reads standard sequencing file formats and provides common
bioinformatics operations such as sequence manipulation, alignment, variant
calling, and differential expression.

## Sequences

DNA, RNA, and protein sequences have distinct types. That prevents you from
accidentally passing one kind of sequence to a function that expects another.
Positions are zero-based, and slice end indices are exclusive.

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

If a sequence contains a character outside its valid alphabet, Monty reports
an error immediately when you construct the sequence.

```monty-error
use "bio"

bio.dna("ACGU")
```

```text
error (line 3): 'U' at position 3 is not a DNA base
  try: bio.rna reads a sequence written with U
```

Use `find` to search for motifs with allowed mismatches, and use `align` to
perform sequence alignment with gaps.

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

`fasta`, `fastq`, `bam`, `vcf`, `bed`, and `gff` return streams that read one
record at a time. You can process files larger than memory without loading
them all at once, and compressed files are decompressed automatically. The
example files on this page are synthetic and live in `examples/data/bio`.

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

You can open an indexed genome once and fetch slices from any contig and
coordinate range.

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

A sequencer reports a quality score for every base. `bio.genotype` propagates
that uncertainty into a `Dist` rather than collapsing it to a single label.
The type checker refuses to branch on that distribution in an `if` statement
until you specify a confidence threshold with `@`.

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

`bio.call_variants` runs this genotype calculation at every position across a
file of aligned reads.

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

`bio.differential` compares gene expression counts between two groups of
samples. It normalises for sequencing depth in each sample and adjusts p-values
for multiple testing across all genes.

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

See the [package page](/packages/bio) for k-mers, genomic intervals, read
mapping, multiple sequence alignment, and phylogenetic trees.
