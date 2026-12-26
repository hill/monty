# %% [markdown] title
# # Which genes answer to the treatment?
#
# Read counts for each gene in control and treated samples. The counts are
# synthetic, and eight genes were made to respond. An analysis that works
# should find those eight and no others.

# %% setup
use "bio"
use "math"
use "plot"
# %% counts
let counts = bio.read_counts("examples/data/bio/counts.tsv")
let samples = counts.samples()
samples
# %% [markdown]
# ## Testing every gene
#
# Counts vary more than a Poisson model allows, so each gene gets a dispersion
# of its own, $"var" = mu + alpha mu^2$, shrunk towards what genes with a
# similar mean show.

# %% tested
fn group(prefix: str) -> str[] => samples.filter(fn(s: str) => s.starts_with(prefix))
let genes = counts.differential(group("control"), group("treated"))
let tested = genes.filter(fn(g: bio.Expression) => g.adjusted != missing)
Table(tested)
# %% volcano
let rate = slider(0.01, 0.2, value: 0.05, step: 0.01, label: "False discovery rate")
rate
# %% chart
plot.volcano(tested.map(fn(g: bio.Expression) => g.log2_fold), tested.map(fn(g: bio.Expression) => g.adjusted ?? 1), names: tested.map(fn(g: bio.Expression) => g.gene), title: "Treated against control")
# %% [markdown]
# ## The genes that respond

# %% responders
let found = tested.filter(fn(g: bio.Expression) => g.adjusted ?? 1 < rate).sort(by: fn(g: bio.Expression) => abs(g.shrunk), desc: true)
Table(found.map(fn(g: bio.Expression) => {gene: g.gene, fold_change: round(math.exp(g.shrunk * math.log(2)), 2), adjusted_p: g.adjusted ?? 1}))
# %% verdict
let made = range(1, 9).map(fn(i: num) => "syn${i}")
{responding: len(found), planted: len(made), all_found: made.all(fn(g: str) => found.any(fn(f: bio.Expression) => f.gene == g))}
