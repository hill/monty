# Recovering a family tree from its living members. Five species descend from
# one gene down a tree the program knows, and the alignment has to find it.
# Run: monty run demos/genomes/family.mt

use "bio"
use "./data.mt"

## A copy with a share of its bases changed and, now and then, a codon lost.
fn evolve(seq: str, rate: num) -> str {
  let out = ""
  let skip = 0
  for base in seq {
    let roll = Random.next()
    if skip > 0 {
      skip = skip - 1
    } else if roll < rate / 20 {
      skip = 2
    } else if roll < rate {
      out = out + "ACGT".replace(base, "")[floor(Random.next() * 3)]
    } else {
      out = out + base
    }
  }
  return out
}

fn entry(name: str, letters: str) -> bio.Entry {
  return {name: name, description: "", seq: bio.dna(letters)}
}

## Two cats, two dogs and a seal, in no helpful order.
fn living(ancestor: str) -> bio.Entry[] {
  let cats = evolve(ancestor, 0.1)
  let dogs = evolve(ancestor, 0.1)
  return [
    entry("lion", evolve(cats, 0.02)),
    entry("wolf", evolve(dogs, 0.02)),
    entry("seal", evolve(ancestor, 0.25)),
    entry("tiger", evolve(cats, 0.02)),
    entry("jackal", evolve(dogs, 0.02)),
  ]
}

## The tree the sequences themselves imply.
fn family(sequences: bio.Entry[]) -> bio.Tree {
  return bio.msa_tree(bio.msa(sequences))
}

fn ancestor() -> str {
  let gene = bio.fasta(data.path("genome.fa")).collect()[0].seq
  return gene.slice(600, 1000).text()
}

fn main() {
  seed(7)
  let sequences = living(ancestor())
  let alignment = bio.msa(sequences)
  print("aligned ${len(sequences)} sequences into ${len(alignment.consensus())} columns\n")
  for row in alignment.rows() {
    print(row.name.pad_end(7), row.row[0:60])
  }
  let tree = bio.msa_tree(alignment)
  print("\n${tree.newick()}\n")
  for name in tree.leaves() {
    print(name)
  }
  let cats = tree.branch_distance("lion", "tiger")
  print("\nlion to tiger ${round(cats, 3)}, lion to seal ${round(tree.branch_distance("lion", "seal"), 3)}")
}

test "the pairs come out as pairs, and the seal stays outside" {
  seed(7)
  let tree = family(living(ancestor()))
  let order = tree.leaves().join(" ")
  assert order.contains("lion tiger") or order.contains("tiger lion")
  assert order.contains("wolf jackal") or order.contains("jackal wolf")
  assert tree.branch_distance("lion", "tiger") < tree.branch_distance("lion", "wolf")
  assert tree.branch_distance("lion", "wolf") < tree.branch_distance("lion", "seal")
}

test "an alignment of one sequence has no tree to find" {
  assert fails {
    family([entry("alone", "ACGTACGT")])
  }
}
