"""Writes hardy_weinberg.tsv and haplotypes.tsv, and prints the linkage values
the tests quote.

    uv run --with scipy python population.py
"""

import random
from fractions import Fraction as F
from math import factorial as f

import numpy as np
from scipy.optimize import minimize
from scipy.stats import chi2


def chance(n, hets, rare):
    """Equation 1 of Wigginton et al. 2005, Am J Hum Genet 76, 887."""
    aa, common = (rare - hets) // 2, 2 * n - rare
    bb = n - aa - hets
    return F(2**hets * f(n) * f(rare) * f(common), f(aa) * f(hets) * f(bb) * f(2 * n))


with open("hardy_weinberg.tsv", "w") as out:
    for aa, ab, bb in [(1469, 138, 5), (17, 57, 26), (0, 21, 79), (50, 14, 57), (10, 0, 10), (100, 0, 0), (3, 1, 2)]:
        n, rare = aa + ab + bb, 2 * min(aa, bb) + ab
        table = [chance(n, h, rare) for h in range(rare % 2, rare + 1, 2)]
        assert sum(table) == 1
        exact = sum(c for c in table if c <= chance(n, ab, rare))
        p = F(2 * aa + ab, 2 * n)
        expected = [p * p * n, 2 * p * (1 - p) * n, (1 - p) ** 2 * n]
        x = sum((o - e) ** 2 / e for o, e in zip((aa, ab, bb), expected) if e)
        print(aa, ab, bb, repr(float(chi2.sf(float(x), 1))), repr(float(exact)), sep="\t", file=out)

ab, a_, b_, __ = (F(x, 2000) for x in (474, 611, 142, 773))
a, b = ab + a_, ab + b_
d = ab - a * b
print("d", float(d), "d'", float(d / min(a * (1 - b), (1 - a) * b)), "r2", float(d * d / (a * (1 - a) * b * (1 - b))))

random.seed(2)
with open("haplotypes.tsv", "w") as out:
    for weights in [(5, 1, 1, 3), (4, 3, 2, 1), (6, 0, 1, 3)]:
        people = [random.choices(range(4), weights, k=2) for _ in range(120)]
        x = [p // 2 + q // 2 for p, q in people]
        y = [p % 2 + q % 2 for p, q in people]

        def loss(z):
            h = np.exp(z - z.max())
            h = (h / h.sum()).reshape(2, 2)
            total = 0.0
            for i, j in zip(x, y):
                pairs = [(p, q) for p in range(4) for q in range(4) if p // 2 + q // 2 == i and p % 2 + q % 2 == j]
                total -= np.log(sum(h.flat[p] * h.flat[q] for p, q in pairs))
            return total

        best = min((minimize(loss, np.random.default_rng(s).normal(size=4), method="Nelder-Mead",
                             options={"xatol": 1e-10, "fatol": 1e-12, "maxiter": 20000}) for s in range(3)), key=lambda r: r.fun)
        h = np.exp(best.x - best.x.max())
        print("".join(map(str, x)), "".join(map(str, y)), *(f"{v:.9f}" for v in h / h.sum()), sep="\t", file=out)
