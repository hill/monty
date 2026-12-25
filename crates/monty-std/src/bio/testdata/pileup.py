"""Simulates reads.bam and writes the pileup samtools makes of it.

    uv run --with pysam python pileup.py
"""

import random
import re

import pysam

random.seed(4)
contigs = {"one": 700, "two": 300}
genome = {n: "".join(random.choice("ACGT") for _ in range(k)) for n, k in contigs.items()}
header = {"HD": {"VN": "1.6", "SO": "coordinate"}, "SQ": [{"SN": n, "LN": k} for n, k in contigs.items()]}
reads = []
for i in range(420):
    name = "one" if i < 300 else "two"
    start = random.randrange(contigs[name] - 70)
    shape = random.choice(["40M", "10M2I30M", "20M3D18M", "5S35M", "12M20N20M", "30M1P8M4S", "18M1I1D20M"])
    at, seq = start, []
    for n, op in re.findall(r"(\d+)([A-Z])", shape):
        n = int(n)
        if op == "M":
            seq += [c if random.random() > 0.05 else random.choice("ACGTN") for c in genome[name][at : at + n]]
        if op in "IS":
            seq += [random.choice("ACGT") for _ in range(n)]
        if op in "MDN":
            at += n
    read = pysam.AlignedSegment(pysam.AlignmentHeader.from_dict(header))
    read.query_name = f"r{i}"
    read.query_sequence = "".join(seq)
    read.flag = random.choice([0, 0, 0, 16, 16, 256, 1024, 512, 4, 2048])
    read.reference_id = list(contigs).index(name)
    read.reference_start = start
    read.mapping_quality = random.choice([0, 3, 5, 20, 60])
    read.cigarstring = shape
    read.query_qualities = pysam.qualitystring_to_array("".join(chr(33 + random.randint(2, 41)) for _ in seq))
    reads.append(read)
reads.sort(key=lambda r: (r.reference_id, r.reference_start))
with pysam.AlignmentFile("reads.bam", "wb", header=header) as out:
    for read in reads:
        out.write(read)

text = pysam.mpileup("-B", "-A", "-x", "-Q", "13", "-q", "5", "reads.bam")
with open("pileup.tsv", "w") as out:
    for line in text.splitlines():
        chrom, position, _, _, bases, _ = line.split("\t")
        bases = re.sub(r"\^.", "", bases)
        plain, i = "", 0
        while i < len(bases):
            if bases[i] in "+-":
                n = re.match(r"\d+", bases[i + 1 :]).group()
                i += 1 + len(n) + int(n)
                continue
            plain += bases[i]
            i += 1
        counts = [sum(plain.count(c) for c in (b, b.lower())) for b in "ACGT"]
        reverse = sum(plain.count(b) for b in "acgt")
        if sum(counts):
            print(chrom, int(position) - 1, *counts, reverse, sep="\t", file=out)
