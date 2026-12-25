"""Makes the sample files in this directory. Everything is synthetic: a random
genome of two short chromosomes, three invented genes, and reads drawn from one
invented person. No sequence here comes from a living thing.

    python generate.py
"""

import gzip
import random

rng = random.Random(2024)
STOPS = {"TAA", "TAG", "TGA"}
PAIR = str.maketrans("ACGT", "TGCA")


def bases(n):
    return "".join(rng.choice("ACGT") for _ in range(n))


def flip(seq):
    return seq.translate(PAIR)[::-1]


def coding(codons):
    body = []
    while len(body) < codons - 2:
        codon = bases(3)
        if codon not in STOPS:
            body.append(codon)
    return "ATG" + "".join(body) + "TAA"


genome = {"chr1": list(bases(6000)), "chr2": list(bases(3000))}
features = []


def gene(name, chrom, strand, exons):
    """Writes a coding sequence over the exons, which run along the genome."""
    length = sum(b - a for a, b in exons)
    seq = coding(length // 3)
    along = seq if strand == "+" else flip(seq)
    at = 0
    parts = []
    for a, b in exons:
        genome[chrom][a:b] = along[at : at + b - a]
        parts.append((a, b, at if strand == "+" else length - at - (b - a)))
        at += b - a
    row = lambda kind, a, b, phase, attrs: features.append(
        f"{chrom}\tsynthetic\t{kind}\t{a + 1}\t{b}\t.\t{strand}\t{phase}\t{attrs}"
    )
    row("gene", exons[0][0], exons[-1][1], ".", f"ID=gene:{name};Name={name}")
    row("mRNA", exons[0][0], exons[-1][1], ".", f"ID={name}.1;Parent=gene:{name};gene={name}")
    for a, b, before in parts:
        row("CDS", a, b, -before % 3, f"ID=cds:{name}.1;Parent={name}.1")


gene("synA", "chr1", "+", [(500, 700), (900, 1000), (1300, 1450)])
gene("synB", "chr1", "-", [(3000, 3150), (3400, 3700)])
gene("synC", "chr2", "+", [(600, 1200)])
genome = {name: "".join(seq) for name, seq in genome.items()}

with open("genome.fa", "w") as f:
    for name, seq in genome.items():
        f.write(f">{name} synthetic\n")
        f.writelines(seq[i : i + 60] + "\n" for i in range(0, len(seq), 60))

with open("genes.gff3", "w") as f:
    f.write("##gff-version 3\n# synthetic genes\n" + "\n".join(features) + "\n")

with open("targets.bed", "w") as f:
    f.write("# synthetic capture targets\n")
    f.write("chr1\t450\t1500\tsynA\t0\t+\nchr1\t2950\t3750\tsynB\t0\t-\nchr2\t500\t1300\tsynC\t0\t+\n")

# The person: a base changed on one chromosome copy, or on both.
sites = []
copies = {name: [list(seq), list(seq)] for name, seq in genome.items()}
for chrom, places in {"chr1": [610, 950, 2200, 3100, 3555, 5000], "chr2": [700, 1005, 2500]}.items():
    for i, at in enumerate(places):
        ref = genome[chrom][at]
        alt = {"A": "G", "G": "A", "C": "T", "T": "C"}[ref] if i % 3 else {"A": "C", "C": "A", "G": "T", "T": "G"}[ref]
        both = i % 3 == 2
        copies[chrom][0][at] = alt
        if both:
            copies[chrom][1][at] = alt
        sites.append((chrom, at, ref, alt, "1/1" if both else "0/1"))

with open("truth.vcf", "w") as f:
    f.write("##fileformat=VCFv4.3\n##source=synthetic\n")
    f.writelines(f"##contig=<ID={n},length={len(s)}>\n" for n, s in genome.items())
    f.write('##FORMAT=<ID=GT,Number=1,Type=String,Description="Genotype">\n')
    f.write("#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\tFORMAT\tsynthetic\n")
    f.writelines(f"{c}\t{p + 1}\t.\t{r}\t{a}\t.\tPASS\t.\tGT\t{g}\n" for c, p, r, a, g in sites)

LENGTH, DEPTH = 100, 30
reads = []
for chrom, seq in genome.items():
    for _ in range(len(seq) * DEPTH // LENGTH):
        at = rng.randrange(len(seq) - LENGTH + 1)
        source = copies[chrom][rng.randrange(2)][at : at + LENGTH]
        scores = [max(2, min(40, int(rng.gauss(36, 4)) - i // 12)) for i in range(LENGTH)]
        called = [
            rng.choice([x for x in "ACGT" if x != b]) if rng.random() < 10 ** (-q / 10) else b
            for b, q in zip(source, scores)
        ]
        reads.append((chrom, at, rng.random() < 0.5, "".join(called), scores))
reads.sort(key=lambda r: (r[0], r[1]))
letters = lambda scores: "".join(chr(q + 33) for q in scores)

with open("aligned.sam", "w") as f:
    f.write("@HD\tVN:1.6\tSO:coordinate\n")
    f.writelines(f"@SQ\tSN:{n}\tLN:{len(s)}\n" for n, s in genome.items())
    f.write("@CO\tsynthetic reads placed where they were drawn from\n")
    for i, (chrom, at, back, seq, scores) in enumerate(reads):
        flag = 16 if back else 0
        f.write(f"syn{i}\t{flag}\t{chrom}\t{at + 1}\t60\t{LENGTH}M\t*\t0\t0\t{seq}\t{letters(scores)}\n")

order = list(enumerate(reads))
rng.shuffle(order)
with gzip.GzipFile("reads.fastq.gz", "wb", mtime=0) as f:
    for i, (_, _, back, seq, scores) in order:
        seq, scores = (flip(seq), scores[::-1]) if back else (seq, scores)
        f.write(f"@syn{i} synthetic\n{seq}\n+\n{letters(scores)}\n".encode())

# Forty genes in two groups of four, of which the first eight change fourfold.
with open("counts.tsv", "w") as f:
    names = [f"{g}{i}" for g in ("control", "treated") for i in range(1, 5)]
    f.write("gene\t" + "\t".join(names) + "\n")
    depth = [rng.uniform(0.7, 1.4) for _ in names]
    for g in range(40):
        mean = 10 ** rng.uniform(1.7, 3.3)
        change = (4 if g % 2 else 0.25) if g < 8 else 1
        row = []
        for j, d in enumerate(depth):
            mu = mean * d * (change if j >= 4 else 1)
            rate = rng.gammavariate(20, mu / 20)
            row.append(max(0, round(rng.gauss(rate, rate**0.5))))
        f.write(f"syn{g + 1}\t" + "\t".join(map(str, row)) + "\n")
