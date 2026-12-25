"""Simulates counts.tsv and writes what PyDESeq2 makes of it to deseq2.tsv and
size_factors.tsv.

    uv run --with pydeseq2 python expression.py

No gene here has a dispersion at its floor or far off the trend. DESeq2 weighs
such genes afresh on each pass of its trend fit and PyDESeq2 drops them for
good, so this is the ground where the two agree. Cook's filtering, outlier
replacement and independent filtering are off, since bio does none of them.
"""

import numpy as np
import pandas as pd
from pydeseq2.dds import DeseqDataSet
from pydeseq2.ds import DeseqStats

rng = np.random.default_rng(8)
genes, per_group = 300, 6
mean = np.exp(rng.uniform(np.log(20), np.log(5000), genes))
dispersion = (0.15 + 3 / mean) * np.exp(rng.normal(0, 0.4, genes))
fold = np.where(rng.random(genes) < 0.2, rng.normal(0, 1.5, genes), 0)
depth = rng.uniform(0.6, 1.7, 2 * per_group)
group = np.repeat([0, 1], per_group)
mu = mean[:, None] * depth * 2.0 ** (fold[:, None] * group)
size = 1 / dispersion[:, None]
counts = rng.negative_binomial(size, size / (size + mu))
counts[7] = 0
counts[11, :per_group] = 0
names = [f"g{i}" for i in range(genes)]
samples = [f"{'ab'[g]}{i}" for i, g in enumerate(group)]
table = pd.DataFrame(counts, index=pd.Index(names, name="gene"), columns=samples)
table.to_csv("counts.tsv", sep="\t")

meta = pd.DataFrame({"condition": ["ab"[g] for g in group]}, index=samples)
dds = DeseqDataSet(counts=table.T, metadata=meta, design="~condition", refit_cooks=False, quiet=True)
dds.deseq2()
stats = DeseqStats(dds, contrast=["condition", "b", "a"], cooks_filter=False, independent_filter=False, quiet=True)
stats.summary()
plain = stats.results_df.copy()
stats.lfc_shrink(coeff="condition[T.b]")
out = plain[["baseMean", "log2FoldChange", "lfcSE", "stat", "pvalue", "padj"]].copy()
out["dispersion"] = dds.var["dispersions"]
out["shrunk"] = stats.results_df["log2FoldChange"]
out["genewise"] = dds.var["genewise_dispersions"]
out.to_csv("deseq2.tsv", sep="\t", float_format="%.12g")
np.savetxt("size_factors.tsv", dds.obs["size_factors"].to_numpy(), fmt="%.15g")
ratio = dds.var["genewise_dispersions"] / dds.var["fitted_dispersions"]
print(dds.uns["trend_coeffs"], dds.uns["prior_disp_var"], ratio.min(), ratio.max())
