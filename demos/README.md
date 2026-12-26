# Demos

Every program in this directory runs from the root of the repository and
includes its own tests.

```sh
cargo build --release -p monty-cli
target/release/monty run demos/genomes/variants.mt
target/release/monty test demos
```

Because a sequencer's base call is uncertain, the genotype in `variants.mt` is
a probability distribution. Monty requires your code to specify a confidence
threshold before branching on a distribution:

```monty
if (call.genotype == "het") @ 0.99 {
  return "one copy"
}
```

## Genomes

These demos use synthetic sequencing reads and a synthetic reference genome
stored in `examples/data/bio`.

| Program | What it does |
|---|---|
| [variants](genomes/variants.mt) | Calls genetic variants from aligned reads and describes each effect on a protein |
| [expression](genomes/expression.mt) | Ranks genes that respond to a treatment and plots a volcano chart |
| [mapping](genomes/mapping.mt) | Aligns 2,700 reads to a genome and writes a BAM file |
| [coverage](genomes/coverage.mt) | Identifies genes with sequencing depth that is too low to be reliable |
| [quality](genomes/quality.mt) | Trims and filters a FASTQ file and charts where read quality drops |
| [genome_size](genomes/genome_size.mt) | Estimates genome size from the distribution of 21-base k-mers |
| [orfs](genomes/orfs.mt) | Finds candidate genes without using existing annotations |
| [family](genomes/family.mt) | Aligns five species and reconstructs their phylogenetic tree |

## Science and statistics

| Program | What it does |
|---|---|
| [trial](science/trial.mt) | Analyses survival data in a leukaemia trial using Kaplan-Meier, log-rank and Cox methods |
| [ab_test](science/ab_test.mt) | Estimates the probability that a new page outperforms the old one before deciding to ship |
| [epidemic](science/epidemic.mt) | Fits a model to a synthetic flu outbreak in a boarding school |
| [aemo](science/aemo.mt) | Compares South Australian Christmas Day operational demand in 2025 and 2026. Pass `christmas.html` to save an interactive page. |
| [keeling](science/keeling.mt) | Estimates how quickly atmospheric carbon dioxide is rising from 44 years of real readings, along with the uncertainty |
| [village](science/village.mt) | Simulates an outbreak one event at a time, where random chance can stop it early |
| [magnet](science/magnet.mt) | Samples the Ising model and compares the results against the exact analytical solution |
| [boiling_point](science/boiling_point.mt) | Fits a regression whose residuals identify a single faulty measurement |
| [pendulum](science/pendulum.mt) | Estimates gravity using checked physical units and propagated uncertainty |
| [law_school](science/law_school.mt) | Reproduces the classic introductory example of the bootstrap |
| [irises](science/irises.mt) | Computes principal components and clusters on the iris dataset |
| [power](science/power.mt) | Calculates the sample size that a study requires |
| [screening](science/screening.mt) | Computes what a positive diagnostic test implies given a base rate |
| [planets](science/planets.mt) | Demonstrates tables and column-wise arithmetic |

## Imaging

Each demo generates a synthetic image with a known ground truth. Its tests
compare the computed result against that known value.

| Program | What it does |
|---|---|
| [cells](imaging/cells.mt) | Counts and measures touching cells, showing how the count changes with the threshold |
| [gel](imaging/gel.mt) | Estimates DNA fragment sizes and quantities from a gel image using a reference ladder |
| [overlap](imaging/overlap.mt) | Measures how much of one protein overlaps another, both before and after background subtraction |

## Robots

These demos require no physical hardware and use synthetic data.

| Program | What it does |
|---|---|
| [find_crystal](robots/find_crystal.mt) | Triangulates a crystal from two camera views, checking coordinate frames before running |
| [slow_policy](robots/slow_policy.mt) | Simulates how a slow or stalled policy affects a robot control plan |
| [stiffness](robots/stiffness.mt) | Fits gel stiffness using data from two sensors with separate clocks |

## Elucidation

Each demo evaluates evidence against competing explanations.

| Program | What it does |
|---|---|
| [enzyme](elucidation/enzyme.mt) | Estimates how puromycin changes enzyme kinetics using reaction rates published in 1974 |
| [outbreak](elucidation/outbreak.mt) | Tests the textbook model of a 1978 flu outbreak, which matches the curve shape but misses the total |
| [stones](elucidation/stones.mt) | Explains Simpson's paradox using a causal graph |
| [decay](elucidation/decay.mt) | Shows two half-lives that one counter cannot distinguish, and adds a second counter that separates them |

## Apps

| Program | What it does |
|---|---|
| [todo](apps/todo/main.mt) | Serves both an HTML page and a JSON API over one shared service |
| [shorten](apps/shorten.mt) | Implements a URL shortener backed by SQLite |
| [poll](apps/poll/main.mt) | Runs a live poll that updates every connected client |
| [webhook](apps/webhook.mt) | Validates incoming webhooks and reports every error in a payload at once |
| [jobs](apps/jobs.mt) | Implements a job queue whose tests control a simulated clock |
| [stock](apps/stock.mt) | Runs the same checkout flow against memory, a live server and a wrapper |
| [spend](apps/spend.mt) | Provides a command-line ledger with one subcommand per operation |
| [sales](apps/sales.mt) | Generates a summary report from a messy CSV export |

## Services

| Program | What it does |
|---|---|
| [greeter](services/greeter.mt) | Defines a service and a layer, with a test that swaps in a mock layer |
| [caching](services/caching.mt) | Wraps a cache and a request counter around any underlying source |

## Notebooks

Open any notebook with `monty notebook`, or render it to a standalone page with
`monty export`.

| Notebook | What it does |
|---|---|
| [boiling_point](notebooks/boiling_point.mt) | Fits Forbes's 1857 measurements and identifies the single outlier |
| [expression](notebooks/expression.mt) | Identifies genes that respond to a treatment using synthetic read counts |

## The language

| Program | What it does |
|---|---|
| [properties](language/properties.mt) | Uses property-based tests that generate random inputs and shrink failing cases |
| [calculator](language/calculator.mt) | Evaluates arithmetic expressions using precedence climbing |
| [routes](language/routes.mt) | Finds the shortest route across a railway map |
| [sudoku](language/sudoku.mt) | Solves Sudoku puzzles with backtracking |
| [mandelbrot](language/mandelbrot.mt) | Renders the Mandelbrot set as a stream of rows |
| [life](language/life.mt) | Simulates Conway's Game of Life on a toroidal grid |
