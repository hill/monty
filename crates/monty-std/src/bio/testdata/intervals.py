"""Writes intervals.tsv: two random sets of ranges and what bioframe makes of
them.

    uv run --with bioframe python intervals.py
"""

import bioframe as bf
import numpy as np
import pandas as pd

rng = np.random.default_rng(4)


def ranges(n):
    start = rng.integers(0, 2000, n)
    return pd.DataFrame(
        {"chrom": rng.choice(["x", "y"], n), "start": start, "end": start + rng.integers(1, 60, n), "name": np.arange(n).astype(str)}
    )


a, b = ranges(40), ranges(40)
out = []


def put(kind, table, columns):
    for row in table[columns].astype(object).itertuples(index=False):
        out.append("\t".join([kind, *map(str, row)]))


where = ["chrom", "start", "end"]
put("a", a, [*where, "name"])
put("b", b, [*where, "name"])
put("merge", bf.merge(a, min_dist=0)[where], where)
put("gap", bf.merge(a, min_dist=25)[where], where)
put("subtract", bf.subtract(a, b), [*where, "name"])
pairs = bf.overlap(a, b, how="inner", return_overlap=True, suffixes=("", "_b"))
pairs = pairs.rename(columns={c: c for c in pairs.columns})
put("overlap", pairs, ["name", "name_b", "overlap_start", "overlap_end"])
put("coverage", bf.coverage(a, b), ["name", "coverage"])
near = bf.closest(a, b, suffixes=("", "_b"))
put("closest", near, ["name", "distance"])
open("intervals.tsv", "w").write("\n".join(out) + "\n")
