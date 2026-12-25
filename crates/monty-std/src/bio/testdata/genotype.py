"""Writes genotype.tsv, posteriors for reference A and alternative G worked out
at 60 digits from equation 2 of DePristo et al. 2011, Nature Genetics 43, 491.

    python3 genotype.py > genotype.tsv
"""

from decimal import Decimal as D
from decimal import getcontext

getcontext().prec = 60
CASES = [
    ("AAAAAAAAAA", "IIIIIIIIII"),
    ("AAAAAGGGGG", "IIIIIIIIII"),
    ("GGGGGGGGGG", "IIIIIIIIII"),
    ("AAAAAAAAAG", "IIIIIIIII5"),
    ("AAAAAAAAAG", "IIIIIIIIII"),
    ("GG", "55"),
    ("GAGCTG", "I5+?I!"),
    ("AG" * 40, "?5" * 40),
]
for bases, scores in CASES:
    for ploidy in (2, 1):
        h = D("0.001")
        prior = [1 - h, D(0), h] if ploidy == 1 else [1 - h * 3 / 2, h, h / 2]
        for b, q in zip(bases, scores):
            e = min(D(10) ** (D(ord(q) - 33) / -10), D("0.75"))
            r, a = (1 - e if b == "A" else e / 3), (1 - e if b == "G" else e / 3)
            prior = [prior[0] * r, prior[1] * (r + a) / 2, prior[2] * a]
        total = sum(prior)
        chances = [p / total for p in prior]
        quality = -10 * chances[0].log10()
        print(bases, scores, ploidy, *(f"{c:.15e}" for c in chances), f"{quality:.9f}", sep="\t")
