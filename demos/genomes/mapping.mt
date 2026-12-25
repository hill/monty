# Reads with no known home. Index a genome, place each read by the short words
# it shares with it, and write a BAM the rest of the world can read.
# Run: monty run demos/genomes/mapping.mt [placed.bam]

use "bio"
use "./data.mt"

type Outcome = {
  placed: num,
  unplaced: num,
  sure: num,
  perfect: num,
}

## Whether a read landed somewhere the aligner is confident about. A mapping
## quality of 20 means one placement in a hundred is wrong.
fn confident(read: bio.Aligned) -> bool {
  return read.place != missing and read.mapq >= 20
}

fn summarise(reads: bio.Aligned[]) -> Outcome {
  let placed = reads.filter(fn(r) => r.place != missing)
  let perfect = placed.count(fn(r) => r.tag("NM") == "0")
  let sure = placed.count(confident)
  return {placed: len(placed), unplaced: len(reads) - len(placed), sure: sure, perfect: perfect}
}

fn main() {
  let genome = bio.genome(data.path("genome.fa"))
  let index = genome.index_reads()
  let path = data.report("placed.bam")
  let written = index.map_reads(data.path("reads.fastq.gz")) |> bio.save_bam(path, genome.sam_header())
  print("placed ${written} reads into ${path}\n")

  let reads = bio.bam(path).collect()
  let out = summarise(reads)
  print("${out.placed} placed, ${out.unplaced} left over")
  print("${out.sure} of them confidently, ${out.perfect} with no base out of place\n")

  let places = reads.map(fn(r) => r.place).compact()
  let where = bio.intervals(places)
  for contig in genome.contigs() {
    let covered = where.overlaps(contig.name, 0, contig.length)
    print("${contig.name}: ${len(covered)} reads over ${contig.length} bases")
  }
  for strand in places.map(fn(p: bio.Place) => p.strand).tally() {
    print("${strand.count} reads on the ${strand.value} strand")
  }
}

test "a read taken from the genome goes back where it came from" {
  let genome = bio.genome(data.path("genome.fa"))
  let piece = genome.fetch("chr2", 1500, 1600)
  let read: bio.Read = {name: "test", description: "", seq: piece, quality: bio.quality("I".repeat(100))}
  let placed = genome.index_reads().map_read(read)
  let place: bio.Place = {chrom: "chr2", start: 1500, end: 1600, strand: "+"}
  assert placed.place == place
  assert placed.cigar == "100M"
  assert placed.tag("NM") == "0"
}

test "a read from nowhere in the genome is left unplaced" {
  let seq = bio.dna("AT".repeat(50))
  let read: bio.Read = {name: "junk", description: "", seq: seq, quality: bio.quality("I".repeat(100))}
  let placed = bio.genome(data.path("genome.fa")).index_reads().map_read(read)
  assert placed.place == missing
  assert summarise([placed]) == {placed: 0, unplaced: 1, sure: 0, perfect: 0}
}
