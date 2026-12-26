# Genomes: sequences, the files that hold them, alignment, intervals,
# variants and expression.
#
#     use "bio"
#     let gene = bio.dna("ATGGCCAAATGGTAA")
#     print(gene.reverse_complement(), gene.translate())
#
#     for r in bio.fastq("reads.fastq.gz") {
#       if r.quality.expected_errors() < 1 { print(r.name) }
#     }
#
#     for call in bio.call_variants("sample.bam", "genome.fa") {
#       if (call.genotype == "het") @ 0.99 { print(call.chrom, call.start) }
#     }
#
# Every position counts from 0 and every range stops before its end, whatever
# the file it came from does. The readers and writers convert. Files may be
# plain, gzip or bgzip. A path that ends in .gz, .bgz or .bam is written as
# bgzip.
#
# DNA, RNA and protein are three types, so one cannot stand in for another.
# A function on RNA or protein starts with rna_ or protein_ where DNA has one of
# the same name. Called as a method it needs no prefix, so seq.text() works on
# all three.

# ---- sequences ------------------------------------------------------

## DNA, two bases to a byte. The IUPAC ambiguity codes are all allowed, and
## a slice shares the bases of what it was cut from.
native type Dna

## RNA, held as [Dna] is and written with U.
native type Rna

## Amino acids by their one-letter codes, with `*` for a stop.
native type Protein

## Phred scores, one for each base of a read. A score of 30 says the base is
## wrong one time in a thousand.
native type Quality

## Where a pattern was found, and how many bases differ there.
type Hit = {
  start: num,
  mismatches: num,
}

## An open reading frame, from its start codon through its stop. The range is
## on the forward strand whichever strand is read. [frame] is 0, 1 or 2 from
## the start of the strand that is read.
type Orf = {
  start: num,
  end: num,
  strand: str,
  frame: num,
  protein: Protein,
}

## DNA from its letters, in either case.
##
##     bio.dna("ATGC").reverse_complement()  # GCAT
native fn dna(letters: str) -> Dna

## RNA from its letters. T is refused.
native fn rna(letters: str) -> Rna

## A protein from its one-letter codes.
native fn protein(letters: str) -> Protein

## The letters, in upper case.
native fn text(seq: Dna) -> str

## How many bases there are.
native fn size(seq: Dna) -> num

## The bases from [start] up to [end]. Nothing is copied. An end outside the
## sequence is an error here, where `seq[a:b]` stops at the edge as a str does.
native fn slice(seq: Dna, start: num, end: num) -> Dna

## Several sequences end to end.
native fn joined(parts: Dna[]) -> Dna

## The share of G and C among the bases that are certain, from 0 to 1.
native fn gc(seq: Dna) -> num

## How many of each base. `other` counts the ambiguity codes.
native fn composition(seq: Dna) -> {a: num, c: num, g: num, t: num, other: num}

## The opposite strand, read in its own direction.
native fn reverse_complement(seq: Dna) -> Dna

## Each base's partner, in the same order.
native fn complement(seq: Dna) -> Dna

## The RNA with the same bases as this strand.
native fn transcribe(seq: Dna) -> Rna

## The protein that the codons from the first base spell. [code] is NCBI's
## number for a genetic code, 1 for the standard one, 2 for vertebrate
## mitochondria and 11 for bacteria. An ambiguous codon still names its amino
## acid when every reading of it agrees. Left over bases are dropped.
native fn translate(seq: Dna, code: num = 1, to_stop: bool = false) -> Protein

## Every place a pattern occurs with no more than [mismatches] differences.
## An ambiguity code in the pattern accepts any base it stands for.
native fn find(seq: Dna, pattern: Dna, mismatches: num = 0) -> Hit[]

## How many positions differ between two sequences of one length.
native fn hamming(a: Dna, b: Dna) -> num

## The fewest substitutions, insertions and deletions between two sequences.
native fn edit_distance(a: Dna, b: Dna) -> num

## The open reading frames of both strands, longest first. [min] is in amino
## acids. [any_start] also accepts the other start codons of the genetic code.
native fn orfs(seq: Dna, min: num = 30, code: num = 1, any_start: bool = false) -> Orf[]

## The genetic codes NCBI numbers, for the functions that take a code.
native fn genetic_codes() -> {code: num, name: str}[]

## How often each codon occurs, reading from the first base.
native fn codon_usage(seq: Dna, code: num = 1) -> {codon: str, amino: str, count: num}[]

## The melting temperature in Celsius by nearest neighbours, SantaLucia 1998.
## Salts are millimolar and strands nanomolar.
native fn melting_temperature(seq: Dna, sodium: num = 50, magnesium: num = 0, dntp: num = 0, primer: num = 25, template: num = 25) -> num

## Two degrees for each A or T and four for each G or C, which suits primers
## under 14 bases.
native fn melting_wallace(seq: Dna) -> num

## The melting temperature from GC content and length, for sequences too long
## for nearest neighbours.
native fn melting_gc(seq: Dna, sodium: num = 50, magnesium: num = 0, dntp: num = 0) -> num

## The mass of a single strand in daltons, with a 5' phosphate.
native fn mass(seq: Dna) -> num

## The letters, written with U.
native fn rna_text(seq: Rna) -> str

## How many bases there are.
native fn rna_size(seq: Rna) -> num

## The bases from [start] up to [end].
native fn rna_slice(seq: Rna, start: num, end: num) -> Rna

## The opposite strand, read in its own direction.
native fn rna_reverse_complement(seq: Rna) -> Rna

## The protein that the codons spell, as [translate] reads them.
native fn rna_translate(seq: Rna, code: num = 1, to_stop: bool = false) -> Protein

## The DNA with the same bases.
native fn reverse_transcribe(seq: Rna) -> Dna

## The mass of a single strand in daltons, with a 5' phosphate.
native fn rna_mass(seq: Rna) -> num

## The one-letter codes.
native fn protein_text(seq: Protein) -> str

## How many amino acids there are, stops included.
native fn protein_size(seq: Protein) -> num

## The amino acids from [start] up to [end].
native fn protein_slice(seq: Protein, start: num, end: num) -> Protein

## Every place a pattern occurs. X in the pattern accepts any amino acid.
native fn protein_find(seq: Protein, pattern: Protein, mismatches: num = 0) -> Hit[]

## How many positions differ between two proteins of one length.
native fn protein_hamming(a: Protein, b: Protein) -> num

## The fewest substitutions, insertions and deletions between two proteins.
native fn protein_edit_distance(a: Protein, b: Protein) -> num

## The average mass in daltons.
native fn protein_mass(seq: Protein) -> num

## The mean hydropathy of Kyte and Doolittle. Above 0 is water-averse.
native fn hydropathy(seq: Protein) -> num

## The net charge at a pH.
native fn charge(seq: Protein, ph: num = 7) -> num

## The pH at which the net charge is 0.
native fn isoelectric_point(seq: Protein) -> num

## Scores from the characters of a FASTQ. Files from before 2011 may want an
## [offset] of 64.
native fn quality(letters: str, offset: num = 33) -> Quality

## The characters a FASTQ would hold.
native fn quality_text(scores: Quality) -> str

## The scores as numbers.
native fn scores(quality: Quality) -> num[]

## How many bases of the read are likely to be wrong, which is the sum of
## each one's chance.
native fn expected_errors(quality: Quality) -> num

## Where to cut a read to drop a poor tail, by the rule `bwa -q` uses.
native fn trim_point(quality: Quality, cutoff: num = 20) -> num

## The scores from [start] up to [end].
native fn quality_slice(quality: Quality, start: num, end: num) -> Quality

## The base at a position with the doubt its score carries.
##
##     (r.seq.base_call(r.quality, 10) == "A") @ 0.99
native fn base_call(seq: Dna, quality: Quality, at: num) -> Dist[str]

# ---- k-mers ---------------------------------------------------------

## Counts of every k-mer seen.
native type Kmers

## Every run of [k] bases in order, without those that hold an ambiguity
## code. [k] is at most 32.
native fn kmers(seq: Dna, k: num) -> str[]

## Counts the k-mers of some sequences. [canonical] counts a k-mer and its
## reverse complement as one, which is right when the strand is unknown.
native fn count_kmers(seqs: Dna[], k: num, canonical: bool = true) -> Kmers

## Counts the k-mers of a FASTA or FASTQ file across all cores.
native fn count_file_kmers(path: str, k: num, canonical: bool = true) -> Kmers needs { Fs }

## How often one k-mer was seen.
native fn kmer_count(counts: Kmers, kmer: Dna) -> num

## How many different k-mers were seen.
native fn distinct(counts: Kmers) -> num

## How many k-mers were seen, repeats included.
native fn total(counts: Kmers) -> num

## The most frequent, ties in alphabetical order.
native fn commonest(counts: Kmers, n: num = 10) -> {kmer: str, count: num}[]

## How many k-mers were seen once, twice and so on. The last of the [bins]
## holds everything more frequent.
native fn spectrum(counts: Kmers, bins: num = 100) -> num[]

## The k-mers two sets share over all that either holds, from 0 to 1.
native fn similarity(a: Kmers, b: Kmers) -> num

# ---- files ----------------------------------------------------------

native type _Source
native type _Bam
native type _Vcf

## One sequence of a FASTA file. The name runs to the first space.
type Entry = {
  name: str,
  description: str,
  seq: Dna,
}

## One protein of a FASTA file.
type ProteinEntry = {
  name: str,
  description: str,
  seq: Protein,
}

## One read of a FASTQ file.
type Read = {
  name: str,
  description: str,
  seq: Dna,
  quality: Quality,
}

## A read cut to the bases from [start] up to [end], with their scores.
##
##     r.trim(0, r.quality.trim_point())
fn trim(read: Read, start: num, end: num) -> Read {
  return {
    name: read.name,
    description: read.description,
    seq: slice(read.seq, start, end),
    quality: quality_slice(read.quality, start, end),
  }
}

## A range on a strand of a sequence.
type Place = {
  chrom: str,
  start: num,
  end: num,
  strand: str,
}

## One line of a SAM or BAM file. [place] is missing for a read that did not
## align. A file says where a [mate] starts and not where it ends, so its
## range is one base. [seq] and [quality] run along the forward strand, and
## [tags] is the text of the optional fields, read with [tag].
type Aligned = {
  name: str,
  flag: num,
  place: Place?,
  mapq: num,
  cigar: str,
  mate: Place?,
  insert: num,
  seq: Dna,
  quality: Quality,
  tags: str,
}

## One line of a VCF. [filters] is empty when none were applied and
## `["PASS"]` when all were passed. [calls] has the text of one column per
## sample, whose fields [format] names.
type Variant = {
  chrom: str,
  start: num,
  end: num,
  id: str?,
  ref: str,
  alts: str[],
  quality: num?,
  filters: str[],
  info: Map[str, str],
  format: str[],
  calls: str[],
}

## One line of a BED file. [rest] holds the columns past the sixth.
type Bed = {
  chrom: str,
  start: num,
  end: num,
  name: str?,
  score: num?,
  strand: str?,
  rest: str[],
}

## One line of a GFF3 or GTF file. [kind] is the third column, such as gene,
## exon or CDS.
type Feature = {
  chrom: str,
  source: str?,
  kind: str,
  start: num,
  end: num,
  score: num?,
  strand: str?,
  phase: num?,
  attributes: Map[str, str],
}

native fn _open(path: str) -> _Source needs { Fs }
native fn _next_fasta(file: _Source) -> Entry[]
native fn _next_protein_fasta(file: _Source) -> ProteinEntry[]
native fn _next_fastq(file: _Source) -> Read[]
native fn _next_bed(file: _Source) -> Bed[]
native fn _next_gff(file: _Source) -> Feature[]
native fn _open_bam(path: str) -> _Bam needs { Fs }
native fn _next_bam(file: _Bam) -> Aligned[]
native fn _open_vcf(path: str) -> _Vcf needs { Fs }
native fn _next_vcf(file: _Vcf) -> Variant[]

# Records cross from the readers in batches, since a call for each one would
# cost more than reading it.
fn _each[T](pull: fn() -> T[]) -> Stream[T] {
  let batch = pull()
  while len(batch) > 0 {
    for item in batch {
      yield item
    }
    batch = pull()
  }
}

## The sequences of a FASTA file, one at a time.
fn fasta(path: str) -> Stream[Entry] {
  let file = _open(path)
  return _each(fn() => _next_fasta(file))
}

## The sequences of a protein FASTA file, one at a time.
fn protein_fasta(path: str) -> Stream[ProteinEntry] {
  let file = _open(path)
  return _each(fn() => _next_protein_fasta(file))
}

## The reads of a FASTQ file, one at a time.
fn fastq(path: str) -> Stream[Read] {
  let file = _open(path)
  return _each(fn() => _next_fastq(file))
}

## The lines of a SAM or BAM file, one at a time. The file's content says
## which it is.
fn bam(path: str) -> Stream[Aligned] {
  let file = _open_bam(path)
  return _each(fn() => _next_bam(file))
}

## The variants of a VCF file, one at a time.
fn vcf(path: str) -> Stream[Variant] {
  let file = _open_vcf(path)
  return _each(fn() => _next_vcf(file))
}

## The ranges of a BED file, one at a time.
fn bed(path: str) -> Stream[Bed] {
  let file = _open(path)
  return _each(fn() => _next_bed(file))
}

## The features of a GFF3 or GTF file, one at a time.
fn gff(path: str) -> Stream[Feature] {
  let file = _open(path)
  return _each(fn() => _next_gff(file))
}

## The header text of a SAM or BAM file.
native fn bam_header(path: str) -> str needs { Fs }

## The header text of a VCF file.
native fn vcf_header(path: str) -> str needs { Fs }

## The sample names of a VCF file, in the order of a variant's calls.
native fn vcf_samples(path: str) -> str[] needs { Fs }

## One optional field of an alignment, missing when it has none.
##
##     r.tag("NM")  # how many bases differ from the reference
native fn tag(read: Aligned, name: str) -> str?

native fn _put_fasta[S](entries: S, path: str, width: num) -> num needs { Fs }
native fn _put_protein_fasta[S](entries: S, path: str, width: num) -> num needs { Fs }
native fn _put_fastq[S](reads: S, path: str) -> num needs { Fs }
native fn _put_bam[S](reads: S, path: str, header: str) -> num needs { Fs }
native fn _put_vcf[S](variants: S, path: str, samples: str[], header: str) -> num needs { Fs }
native fn _put_bed[S](ranges: S, path: str) -> num needs { Fs }
native fn _put_gff[S](features: S, path: str) -> num needs { Fs }

## Write sequences to a FASTA file and return how many there were. Every
## write_ function has a save_ partner that takes a stream, so a file larger
## than memory can pass from one to the other.
##
##     bio.fastq("in.fastq.gz").filter(keep) |> bio.save_fastq("out.fastq.gz")
fn write_fasta(entries: Entry[], path: str, width: num = 60) -> num {
  return _put_fasta(entries, path, width)
}

## Write a stream of sequences to a FASTA file.
fn save_fasta(entries: Stream[Entry], path: str, width: num = 60) -> num {
  return _put_fasta(entries, path, width)
}

## Write proteins to a FASTA file.
fn write_protein_fasta(entries: ProteinEntry[], path: str, width: num = 60) -> num {
  return _put_protein_fasta(entries, path, width)
}

## Write a stream of proteins to a FASTA file.
fn save_protein_fasta(entries: Stream[ProteinEntry], path: str, width: num = 60) -> num {
  return _put_protein_fasta(entries, path, width)
}

## Write reads to a FASTQ file.
fn write_fastq(reads: Read[], path: str) -> num {
  return _put_fastq(reads, path)
}

## Write a stream of reads to a FASTQ file.
fn save_fastq(reads: Stream[Read], path: str) -> num {
  return _put_fastq(reads, path)
}

## Write alignments, as BAM when the path ends in .bam and SAM otherwise. The
## header names the sequences they lie on, and comes from [bam_header] or
## [sam_header].
fn write_bam(reads: Aligned[], path: str, header: str) -> num {
  return _put_bam(reads, path, header)
}

## Write a stream of alignments.
fn save_bam(reads: Stream[Aligned], path: str, header: str) -> num {
  return _put_bam(reads, path, header)
}

## Write variants to a VCF file. [header] is the `##` lines to put first, from
## [vcf_header] or written by hand.
fn write_vcf(variants: Variant[], path: str, samples: str[], header: str = "") -> num {
  return _put_vcf(variants, path, samples, header)
}

## Write a stream of variants to a VCF file.
fn save_vcf(variants: Stream[Variant], path: str, samples: str[], header: str = "") -> num {
  return _put_vcf(variants, path, samples, header)
}

## Write ranges to a BED file.
fn write_bed(ranges: Bed[], path: str) -> num {
  return _put_bed(ranges, path)
}

## Write a stream of ranges to a BED file.
fn save_bed(ranges: Stream[Bed], path: str) -> num {
  return _put_bed(ranges, path)
}

## Write features, as GTF when the path ends in .gtf and GFF3 otherwise.
fn write_gff(features: Feature[], path: str) -> num {
  return _put_gff(features, path)
}

## Write a stream of features.
fn save_gff(features: Stream[Feature], path: str) -> num {
  return _put_gff(features, path)
}

## A FASTA file open for reading at any position.
native type Genome

## A sequence's name and length.
type Contig = {
  name: str,
  length: num,
}

## Open a FASTA file, plain or bgzip. An index beside it is used when it is
## there and newer than the file. Otherwise the file is read through once.
native fn genome(path: str) -> Genome needs { Fs }

## The sequences of a genome, in the order of the file.
native fn contigs(genome: Genome) -> Contig[]

## The bases of a range, read from disk without the rest of the file.
native fn fetch(genome: Genome, chrom: str, start: num, end: num) -> Dna

## A whole sequence.
native fn chromosome(genome: Genome, chrom: str) -> Dna

## Write the index beside the file as samtools faidx does, and return its path.
native fn write_index(genome: Genome) -> str needs { Fs }

## A SAM header that names a genome's sequences, for [write_bam].
native fn sam_header(genome: Genome) -> str

# ---- alignment ------------------------------------------------------

## What an alignment has to cover. A global one takes both sequences end to
## end. A local one finds the best matching stretch. A semiglobal one leaves
## gaps at either end free, and fit lays all of the first inside the second.
type AlignMode = str in ["global", "local", "semiglobal", "fit"]

## Substitution scores for proteins.
type ProteinMatrix = "blosum62" or "pam250"

## Two sequences aligned. In the CIGAR an I is a base only the first has and
## a D one only the second has. [identity] and [similarity] are shares of the
## aligned columns.
type Alignment = {
  score: num,
  a_start: num,
  a_end: num,
  b_start: num,
  b_end: num,
  cigar: str,
  identity: num,
  similarity: num,
  gaps: num,
  top: str,
  middle: str,
  bottom: str,
}

## Align two DNA sequences. A gap of n bases costs [open] and then [extend]
## for each after the first. A [band] above 0 looks only that many diagonals
## either side of the one that joins the corners, which is far faster for long
## sequences that are alike, and can miss a better path outside it. It never
## uses more than 1 GB, which holds two sequences of 300,000 bases. Past 16,000
## it works part of the pair out twice, which keeps 80,000 under 300 MB.
native fn align(a: Dna, b: Dna, mode: AlignMode = "global", reward: num = 5, penalty: num = -4, open: num = 10, extend: num = 0.5, band: num = 0) -> Alignment

## Align two proteins. The defaults are those of EMBOSS needle and water.
native fn align_proteins(a: Protein, b: Protein, mode: AlignMode = "global", matrix: ProteinMatrix = "blosum62", open: num = 10, extend: num = 0.5, band: num = 0) -> Alignment

fn _bases(row: str) -> num {
  return len(row) - row.count("-")
}

## The alignment as text, [width] columns to a block, each row between the
## positions it covers. A bar joins equal letters and a colon similar ones.
fn show(alignment: Alignment, width: num = 60) -> str {
  let blocks: str[] = []
  let a = alignment.a_start
  let b = alignment.b_start
  let margin = max(len(str(alignment.a_end)), len(str(alignment.b_end)))
  let gutter = " ".repeat(margin)
  for at in range(0, len(alignment.top), width) {
    let top = alignment.top[at:at + width]
    let bottom = alignment.bottom[at:at + width]
    let a_next = a + _bases(top)
    let b_next = b + _bases(bottom)
    blocks.push([
      "${str(a).pad_start(margin)} ${top} ${a_next}",
      "${gutter} ${alignment.middle[at:at + width]}",
      "${str(b).pad_start(margin)} ${bottom} ${b_next}",
    ].join("\n"))
    a = a_next
    b = b_next
  }
  return blocks.join("\n\n")
}

## Several sequences aligned to each other.
native type Msa

## A tree of sequences with branch lengths.
native type Tree

## How far apart two aligned rows are. Raw is the share of columns that
## differ. The others allow for sites that changed more than once.
type DistanceModel = "raw" or "jukes_cantor" or "kimura"

## Align several sequences, the closest pairs first, along a guide tree.
native fn msa(entries: Entry[], reward: num = 5, penalty: num = -4, open: num = 10, extend: num = 0.5) -> Msa

## Align several proteins.
native fn protein_msa(entries: ProteinEntry[], matrix: ProteinMatrix = "blosum62", open: num = 10, extend: num = 0.5) -> Msa

## The rows with their gaps, in the order the sequences were given.
native fn rows(alignment: Msa) -> {name: str, row: str}[]

## The commonest letter of each column, or a gap where most rows have one.
native fn consensus(alignment: Msa) -> str

## The distance between every pair of rows, over columns where neither has a
## gap.
native fn distances(alignment: Msa, model: DistanceModel = "raw") -> num[][]

## The tree that decided the order of the alignment, missing for a single
## sequence.
native fn guide_tree(alignment: Msa) -> Tree?

## The neighbour-joining tree of an alignment, from Jukes-Cantor distances for
## DNA and Kimura's for proteins.
native fn msa_tree(alignment: Msa) -> Tree

## A tree from a table of distances that assumes one rate of change throughout.
native fn upgma(names: str[], distances: num[][]) -> Tree

## A tree from a table of distances that lets branches change at their own
## rates.
native fn neighbour_joining(names: str[], distances: num[][]) -> Tree

## The tree in Newick format.
native fn newick(tree: Tree) -> str

## The names of the tips, from top to bottom as the tree is drawn.
native fn leaves(tree: Tree) -> str[]

## The length of the path between two tips.
native fn branch_distance(tree: Tree, a: str, b: str) -> num

# ---- intervals ------------------------------------------------------

## A set of ranges, ready for fast lookup.
native type Intervals

## A named range. The name is empty when there is none.
type Region = {
  chrom: str,
  start: num,
  end: num,
  name: str,
}

## A set from any records that have a chrom, a start and an end, such as the
## lines of a BED or GFF file. Positions in what the set returns count along
## the list it was made from.
native fn intervals[R](ranges: R[]) -> Intervals

## The ranges of the set, in the order they were given.
native fn regions(set: Intervals) -> Region[]

## Where in the list the ranges are that share a base with this one.
native fn overlaps(set: Intervals, chrom: str, start: num, end: num) -> num[]

## The closest range and the bases between, 0 when it overlaps or touches.
## Missing when the set has nothing on that chromosome.
native fn nearest(set: Intervals, chrom: str, start: num, end: num) -> {index: num, region: Region, distance: num}?

## Overlapping and touching ranges run together, and those no more than [gap]
## apart.
native fn merge(set: Intervals, gap: num = 0) -> Region[]

## What is left of the first set where the second does not reach.
native fn subtract(a: Intervals, b: Intervals) -> Region[]

## The shared part of every overlapping pair, under the first one's name.
native fn intersect(a: Intervals, b: Intervals) -> Region[]

## For each range of the first set, how many of the second overlap it, and how
## many of its bases they cover.
native fn coverage(a: Intervals, b: Intervals) -> {region: Region, count: num, bases: num, share: num}[]

## How many ranges cover each stretch, leaving out what none does.
native fn depth(set: Intervals) -> {chrom: str, start: num, end: num, depth: num}[]

## Bases covered at least once.
native fn covered(set: Intervals) -> num

# ---- variants -------------------------------------------------------

native type _Pileup
native type _Caller

## No copy of the alternative allele, one, or only copies of it.
type Genotype = "ref" or "het" or "alt"

## What the reads say about one position. [insertions] counts reads with extra
## bases just after it, and [deletions] reads that skip it.
type Pile = {
  chrom: str,
  start: num,
  a: num,
  c: num,
  g: num,
  t: num,
  insertions: num,
  deletions: num,
}

## A site where the reads differ from the reference. [genotype] is a belief,
## so a decision about it names how sure it has to be. [chances] are the exact
## probabilities of ref, het and alt behind it, and [quality] is the phred
## score of the chance that there is no variant.
type VariantCall = {
  chrom: str,
  start: num,
  end: num,
  ref: str,
  alt: str,
  genotype: Dist[Genotype],
  chances: num[],
  quality: num,
  depth: num,
  alt_count: num,
  alt_reverse: num,
}

native fn _open_pileup(path: str, min_mapq: num, min_quality: num) -> _Pileup needs { Fs }
native fn _next_pileup(pileup: _Pileup) -> Pile[]
native fn _open_calls(path: str, reference: str, min_mapq: num, min_quality: num, quality: num, min_count: num, heterozygosity: num, ploidy: num) -> _Caller needs { Fs }
native fn _next_calls(caller: _Caller) -> VariantCall[]

## The bases at every covered position of a SAM or BAM file sorted by
## position. Duplicates, secondary alignments and failed reads are left out,
## and the two reads of a pair count once where they overlap.
fn pileup(path: str, min_mapq: num = 0, min_quality: num = 13) -> Stream[Pile] {
  let file = _open_pileup(path, min_mapq, min_quality)
  return _each(fn() => _next_pileup(file))
}

## Single-base variants, from the model of GATK's first caller. Each read is an
## independent draw from one of the chromosomes, wrong as often as its score
## says. Insertions and deletions are not called, and reads are not realigned
## around them.
##
## [quality] is the least a site needs, [min_count] the fewest reads with the
## alternative, and [heterozygosity] how often two chromosomes differ at a
## base. [ploidy] is 1 or 2.
fn call_variants(path: str, reference: str, min_mapq: num = 20, min_quality: num = 13, quality: num = 20, min_count: num = 2, heterozygosity: num = 0.001, ploidy: num = 2) -> Stream[VariantCall] {
  let caller = _open_calls(path, reference, min_mapq, min_quality, quality, min_count, heterozygosity, ploidy)
  return _each(fn() => _next_calls(caller))
}

## The genotype behind some bases and their scores.
##
##     (bio.genotype(bio.dna("AAGGA"), [30, 30, 30, 30, 30], "A", "G") == "het") @ 0.9
native fn genotype(bases: Dna, scores: num[], ref: str, alt: str, heterozygosity: num = 0.001, ploidy: num = 2) -> Dist[Genotype]

## The genotype of one sample of a VCF as a belief, from its GP, or from its GL
## or PL and how often two chromosomes differ.
native fn vcf_genotype(variant: Variant, sample: num = 0, heterozygosity: num = 0.001) -> Dist[Genotype]

## How many copies of an alternative allele each sample's GT has, missing where
## it was not called.
native fn alt_copies(variant: Variant) -> num?[]

## A line of a VCF from a call, with a GT field that holds the likeliest
## genotype and a GP field that holds the chances.
fn as_variant(call: VariantCall) -> Variant {
  let genotypes = ["0/0", "0/1", "1/1"]
  let best = 0
  for i in range(3) {
    if call.chances[i] > call.chances[best] {
      best = i
    }
  }
  let chances = call.chances.map(fn(c) => str(round(c, 6))).join(",")
  let info: Map[str, str] = Map()
  info["DP"] = str(call.depth)
  return {chrom: call.chrom, start: call.start, end: call.end, id: missing, ref: call.ref, alts: [call.alt], quality: round(call.quality, 2), filters: [], info: info, format: ["GT", "GP"], calls: ["${genotypes[best]}:${chances}"]}
}

## What a change does to a protein. [kind] is synonymous, missense, nonsense,
## frameshift, inframe_insertion, inframe_deletion, inframe_change, start_lost,
## stop_lost or exon_boundary. [residue] counts from 1, as the HGVS names in
## [coding] and [protein] do.
type Change = {
  kind: str,
  residue: num,
  before: str,
  after: str,
  coding: str,
  protein: str,
}

## A coding transcript. [coding] is in the order of the genome, and [skip] is
## how many bases come before the first whole codon.
type Transcript = {
  id: str,
  gene: str?,
  chrom: str,
  strand: str,
  coding: {start: num, end: num}[],
  skip: num,
}

## What replacing [ref] with [alt] at a position of a coding sequence does to
## the protein. The alleles are on the coding strand.
native fn coding_change(cds: Dna, start: num, ref: Dna, alt: Dna, code: num = 1) -> Change

## The coding transcripts among the features of a GFF3 or GTF file.
native fn transcripts(features: Feature[]) -> Transcript[]

## A transcript's coding bases, spliced and on its own strand.
native fn coding_sequence(transcript: Transcript, genome: Genome) -> Dna

## Where a position of the genome falls in the coding sequence, missing when it
## is outside.
native fn coding_position(transcript: Transcript, at: num) -> num?

## What a change to the genome does to a transcript's protein, missing when it
## touches no coding base. [cds] comes from [coding_sequence], and the alleles
## are as a VCF writes them, on the forward strand.
native fn annotate(transcript: Transcript, cds: Dna, start: num, ref: str, alt: str, code: num = 1) -> Change?

## Whether a change is between A and G or between C and T.
native fn is_transition(ref: str, alt: str) -> bool

## Transitions over transversions among single-base variants, near 2 across a
## human genome and near 3 in its exons. Missing when there is no transversion.
fn ti_tv(variants: Variant[]) -> num? {
  let transitions = 0
  let transversions = 0
  let bases = Set(["A", "C", "G", "T"])
  for v in variants {
    for alt in v.alts {
      if bases.has(v.ref) and bases.has(alt) and v.ref != alt {
        if is_transition(v.ref, alt) {
          transitions = transitions + 1
        } else {
          transversions = transversions + 1
        }
      }
    }
  }
  if transversions == 0 {
    return missing
  }
  return transitions / transversions
}

## Whether counts of the three genotypes fit random mating. `p` is the exact
## test of Wigginton 2005. `inbreeding` is the shortfall of heterozygotes, from
## -1 to 1.
native fn hardy_weinberg(ref: num, het: num, alt: num) -> {expected: num[], chi2: num, chi2_p: num, p: num, inbreeding: num}

## Linkage disequilibrium between two sites from each person's count of
## alternative alleles, 0 to 2, in one order. Haplotypes are estimated, since
## genotypes do not say which alleles travel together. Missing when a site does
## not vary.
native fn linkage(a: num[], b: num[]) -> {d: num, d_prime: num, r2: num}?

# ---- mapping reads --------------------------------------------------

## A genome's minimisers and where they lie.
native type ReadIndex

## Index a genome for mapping. Smaller [k] and [w] find more divergent reads
## and take more memory.
native fn index_reads(genome: Genome, k: num = 15, w: num = 10) -> ReadIndex

## Place one read. A read with nowhere to go comes back without a place.
native fn map_read(index: ReadIndex, read: Read) -> Aligned

native fn _next_mapped(index: ReadIndex, file: _Source) -> Aligned[]

## Place every read of a FASTQ file, on all cores and in the file's order. Each
## read is placed alone, so the two ends of a pair do not inform each other.
fn map_reads(index: ReadIndex, path: str) -> Stream[Aligned] {
  let file = _open(path)
  return _each(fn() => _next_mapped(index, file))
}

# ---- expression -----------------------------------------------------

## A table of read counts, genes down and samples across.
native type Counts

## One gene of a comparison. Fold changes are base 2, treated over control.
## [shrunk] pulls the fold change towards 0 by as much as the gene's noise
## warrants, and is the one to rank by. [adjusted] is the false discovery rate
## at this p. Both p-values are missing for a gene with no reads.
type Expression = {
  gene: str,
  base_mean: num,
  log2_fold: num,
  error: num,
  shrunk: num,
  dispersion: num,
  p: num?,
  adjusted: num?,
}

## Read a table of counts, with tabs or commas, genes in the first column and
## samples in the header. The output of featureCounts is understood too.
native fn read_counts(path: str) -> Counts needs { Fs }

## A table of counts from one row for each gene.
native fn counts(genes: str[], samples: str[], values: num[][]) -> Counts

## The gene names, in the order of the rows.
native fn genes(counts: Counts) -> str[]

## The sample names, in the order of the columns.
native fn samples(counts: Counts) -> str[]

## The numbers, one row for each gene.
native fn values(counts: Counts) -> num[][]

## Each gene's length, when the file gave them.
native fn gene_lengths(counts: Counts) -> num[]?

## Counts per million reads.
native fn cpm(counts: Counts) -> Counts

## Transcripts per million, which allows for a long gene catching more reads.
native fn tpm(counts: Counts, lengths: num[]) -> Counts

## How deeply each sample was sequenced against a common reference, by the
## median of ratios.
native fn size_factors(counts: Counts) -> num[]

## Counts divided by their size factors.
native fn normalised(counts: Counts) -> Counts

## Test every gene for a difference between two groups of samples, by the
## negative binomial model of DESeq2. The counts have to be raw. Outlying
## counts are not replaced and no gene is filtered out, so `adjusted` can be
## larger than DESeq2 reports with its own filters on.
native fn differential(counts: Counts, control: str[], treated: str[]) -> Expression[]

## P-values adjusted to the false discovery rate at each.
native fn benjamini_hochberg(p: num[]) -> num[]

# ---- tests ----------------------------------------------------------

test "the central dogma" {
  let gene = dna("ATGGCCAAATGGTAA")
  assert gene.size() == 15
  assert gene.reverse_complement() == dna("TTACCATTTGGCCAT")
  assert gene.transcribe().rna_text() == "AUGGCCAAAUGGUAA"
  assert gene.translate().protein_text() == "MAKW*"
  assert gene.translate(to_stop: true) == protein("MAKW")
  assert gene.transcribe().rna_translate() == gene.translate()
  assert gene.slice(3, 6).text() == "GCC"
  assert gene.gc() == 0.4
}

test "a genetic code changes the protein" {
  assert dna("ATGTGA").translate(code: 1).protein_text() == "M*"
  assert dna("ATGTGA").translate(code: 2).protein_text() == "MW"
}

test "bad letters are refused" {
  assert fails {
    dna("ACGU")
  }
  assert fails {
    dna("ACG").slice(2, 9)
  }
}

test "sequences are sliced as text is" {
  let bases = "ACGTTGCA"
  let seq = dna(bases)
  for (a, b) in [(1, 4), (-3, 8), (0, -2), (5, 99), (6, 2), (-99, 3)] {
    assert text(seq[a:b]) == bases[a:b]
  }
  assert seq[1:4] == slice(seq, 1, 4) and seq[2:][1:3] == dna("TT")
  assert rna("ACGU")[:2] == rna_slice(rna("ACGU"), 0, 2)
  assert protein("MKVL")[-2:] == protein_slice(protein("MKVL"), 2, 4)
}

test "searching allows mismatches" {
  let seq = dna("ACGTACCTACGA")
  assert seq.find(dna("ACGT")).map(fn(h) => h.start) == [0]
  assert seq.find(dna("ACGT"), mismatches: 1).map(fn(h) => h.start) == [0, 4, 8]
  assert seq.find(dna("ACNT")).map(fn(h) => h.start) == [0, 4]
  assert edit_distance(dna("GATTACA"), dna("GCATGCT")) == 4
}

test "canonical k-mers count both strands" {
  let seq = dna("ATGGCC")
  assert seq.kmers(3) == ["ATG", "TGG", "GGC", "GCC"]
  let both = count_kmers([seq, seq.reverse_complement()], 3)
  assert both.kmer_count(dna("ATG")) == 2
  assert both.total() == 8
  assert both.similarity(count_kmers([seq], 3)) == 1
}

test "an alignment prints" {
  let a = align(dna("ACGTACGT"), dna("ACGTCGT"))
  assert a.gaps == 1
  assert a.score == 25
  assert a.show().split("\n") == ["0 ACGTACGT 8", "  |||| |||", "0 ACGT-CGT 7"]
}

test "a call becomes a line of a VCF" {
  let call: VariantCall = {chrom: "1", start: 9, end: 10, ref: "A", alt: "G", genotype: genotype(dna("AAGG"), [30, 30, 30, 30], "A", "G"), chances: [0.01, 0.98, 0.01], quality: 20, depth: 4, alt_count: 2, alt_reverse: 1}
  let line = call.as_variant()
  assert line.calls == ["0/1:0.01,0.98,0.01"]
  assert line.alt_copies() == [1]
  assert (line.vcf_genotype() == "het") @ 0.9
  assert ti_tv([line]) == missing
}

test "a tree from distances" {
  let tree = upgma(["a", "b", "c"], [[0, 2, 6], [2, 0, 6], [6, 6, 0]])
  assert branch_distance(tree, "a", "b") near 2
  assert branch_distance(tree, "a", "c") near 6
}

test "intervals" {
  let set = intervals([{chrom: "1", start: 0, end: 10}, {chrom: "1", start: 5, end: 20}, {chrom: "1", start: 30, end: 40}])
  assert set.overlaps("1", 8, 9) == [0, 1]
  assert len(set.merge()) == 2
  assert set.covered() == 30
  assert (set.nearest("1", 22, 24) as {index: num, region: Region, distance: num}).distance == 2
}

test "a file round trips" {
  let path = "/tmp/monty-bio-test.fastq.gz"
  let reads = [{name: "r1", description: "", seq: dna("ACGT"), quality: quality("IIII")}]
  assert write_fastq(reads, path) == 1
  let back = fastq(path).collect()
  assert back[0].seq == dna("ACGT")
  assert back[0].quality.scores() == [40, 40, 40, 40]
}

test "a poor tail comes off with its scores" {
  let r = {name: "r", description: "", seq: dna("ACGTACGT"), quality: quality("IIIII###")}
  let cut = r.trim(0, r.quality.trim_point())
  assert cut.seq == dna("ACGTA")
  assert cut.quality == quality("IIIII")
}

test "a genotype has to be decided at a confidence" {
  let mixed = genotype(dna("AAAAAGGGGG"), [30, 30, 30, 30, 30, 30, 30, 30, 30, 30], "A", "G")
  assert (mixed == "het") @ 0.99
  let faint = genotype(dna("AAG"), [20, 20, 20], "A", "G")
  assert not ((faint == "het") @ 0.99)
}

test "a coding change is named" {
  let change = coding_change(dna("ATGGCCAAATGGTAA"), 11, dna("G"), dna("A"))
  assert change.kind == "nonsense"
  assert change.protein == "p.Trp4Ter"
}

test "genotype counts far from random mating" {
  assert hardy_weinberg(25, 50, 25).p near 1
  assert hardy_weinberg(50, 0, 50).p < 0.001
}

test "false discovery rate" {
  assert benjamini_hochberg([0.01, 0.02, 0.03, 0.04]).all(fn(q) => q near 0.04)
}

test "one method name serves DNA, RNA and protein" {
  let seq = dna("ATGGCC")
  let message = seq.transcribe()
  assert [seq.text(), message.text(), message.translate().text()] == ["ATGGCC", "AUGGCC", "MA"]
  assert [seq.size(), message.size(), message.translate().size()] == [6, 6, 2]
  assert message.slice(0, 3).rna_text() == "AUG"
  assert message.reverse_complement().text() == "GGCCAU"
}
