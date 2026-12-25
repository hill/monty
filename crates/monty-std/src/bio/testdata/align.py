"""Writes align.tsv, the reference scores for the pairwise aligner.

    uv run --with biopython python align.py > align.tsv
"""

import random

from Bio.Align import PairwiseAligner, substitution_matrices

random.seed(11)
PROTEIN = "ARNDCQEGHILKMFPSTWYV"


def mutate(text, alphabet):
    out = []
    for c in text:
        roll = random.random()
        if roll < 0.12:
            out.append(random.choice(alphabet))
        elif roll < 0.18:
            continue
        else:
            out.append(c)
        if roll > 0.95:
            out.extend(random.choice(alphabet) for _ in range(random.randint(1, 6)))
    return "".join(out)


def aligner(mode, kind, opening, extending):
    a = PairwiseAligner()
    a.mode = "local" if mode == "local" else "global"
    if kind == "dna":
        a.match_score, a.mismatch_score = 5, -4
    else:
        a.substitution_matrix = substitution_matrices.load(kind.upper())
    a.open_gap_score, a.extend_gap_score = -opening, -extending
    if mode == "semiglobal":
        a.end_gap_score = 0
    if mode == "fit":
        # Unpaired ends of the second sequence cost nothing.
        a.end_insertion_score = 0
    return a


for kind in ("dna", "blosum62", "pam250"):
    alphabet = "ACGT" if kind == "dna" else PROTEIN
    for mode in ("global", "local", "semiglobal", "fit"):
        for opening, extending in ((10, 0.5), (11, 1), (2, 2)):
            for _ in range(4):
                base = "".join(random.choice(alphabet) for _ in range(random.randint(5, 80)))
                cut = random.randint(0, len(base) // 3)
                x, y = base[cut:], mutate(base, alphabet) or alphabet[0]
                s = aligner(mode, kind, opening, extending).score(x, y)
                print(mode, kind, opening, extending, x, y, s, sep="\t")
