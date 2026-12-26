# Demos

Every program here runs from the root of the repo and carries its own tests.

```sh
cargo build --release -p monty-cli
target/release/monty run demos/genomes/variants.mt
target/release/monty test demos
```

A sequencer's base call is a guess, so a genotype in `variants.mt` is a
distribution. The program can't act on one until it says how sure it has to be.

```monty
if (call.genotype == "het") @ 0.99 {
  return "one copy"
}
```

## Genomes

The reads and the genome are synthetic, and live in `examples/data/bio`.

| Program | What it does |
|---|---|
| [variants](genomes/variants.mt) | Calls variants from aligned reads and names what each does to a protein |
| [expression](genomes/expression.mt) | Ranks the genes that answer to a treatment, with a volcano plot |
| [mapping](genomes/mapping.mt) | Places 2,700 reads on a genome and writes a BAM |
| [coverage](genomes/coverage.mt) | Finds the genes sequenced too thinly to trust |
| [quality](genomes/quality.mt) | Trims and filters a FASTQ, with a chart of where reads go bad |
| [genome_size](genomes/genome_size.mt) | Estimates a genome's size from its 21-letter words |
| [orfs](genomes/orfs.mt) | Looks for genes with no annotation to help |
| [family](genomes/family.mt) | Aligns five species and recovers their family tree |

## Science and statistics

| Program | What it does |
|---|---|
| [trial](science/trial.mt) | Survival in a leukaemia trial, with Kaplan-Meier, log-rank and Cox |
| [ab_test](science/ab_test.mt) | Asks how likely a new page is to be better before it says to ship |
| [epidemic](science/epidemic.mt) | Fits a made-up outbreak of flu in a boarding school |
| [keeling](science/keeling.mt) | Asks 44 years of real carbon dioxide readings how fast the air is changing, and how far to trust the answer |
| [village](science/village.mt) | Simulates an outbreak one event at a time, where chance can end it early |
| [magnet](science/magnet.mt) | Samples the Ising model and checks it against the exact answer |
| [boiling_point](science/boiling_point.mt) | A regression whose residuals find one bad reading |
| [pendulum](science/pendulum.mt) | Measures gravity with checked units and followed uncertainty |
| [law_school](science/law_school.mt) | The first example of the bootstrap |
| [irises](science/irises.mt) | Principal components and clusters |
| [power](science/power.mt) | How many people a study needs |
| [screening](science/screening.mt) | What a positive test means |
| [planets](science/planets.mt) | Tables and whole-column arithmetic |

## Imaging

Each picture is synthetic. The demo draws it, so its answer is known, and the
tests compare the two.

| Program | What it does |
|---|---|
| [cells](imaging/cells.mt) | Counts and sizes cells that touch, and shows how the count moves with the threshold |
| [gel](imaging/gel.mt) | Reads sizes and amounts of DNA off a gel against its ladder |
| [overlap](imaging/overlap.mt) | Finds how much of one protein sits with another, before and after the background is taken off |

## Robots

No hardware is needed, and the data is synthetic.

| Program | What it does |
|---|---|
| [find_crystal](robots/find_crystal.mt) | Finds a crystal from two camera views, with the frames checked before the run |
| [slow_policy](robots/slow_policy.mt) | Rehearses what a slow or stuck policy does to a plan |
| [stiffness](robots/stiffness.mt) | Fits how stiff a gel is from two sensors with separate clocks |

## Elucidation

Each asks a question of some evidence and compares the explanations.

| Program | What it does |
|---|---|
| [enzyme](elucidation/enzyme.mt) | Finds what puromycin changes in an enzyme, from rates published in 1974 |
| [outbreak](elucidation/outbreak.mt) | Tests the textbook story of a 1978 flu outbreak, which fits the curve and not the total |
| [stones](elucidation/stones.mt) | Works through Simpson's paradox with a graph of causes |
| [decay](elucidation/decay.mt) | Shows two half-lives that one counter cannot put in order, and a second that can |

## Apps

| Program | What it does |
|---|---|
| [todo](apps/todo/main.mt) | A page for people and an API for programs, over one service |
| [shorten](apps/shorten.mt) | A URL shortener on SQLite |
| [poll](apps/poll/main.mt) | A poll that moves on every open screen |
| [webhook](apps/webhook.mt) | A receiver that lists everything wrong with a payload at once |
| [jobs](apps/jobs.mt) | A job queue whose tests own the clock |
| [stock](apps/stock.mt) | One checkout run against memory, a server and a wrapper |
| [spend](apps/spend.mt) | A command-line ledger, one subcommand per operation |
| [sales](apps/sales.mt) | A report from a messy CSV export |

## Services

| Program | What it does |
|---|---|
| [greeter](services/greeter.mt) | A service, a layer, and a test that swaps the layer |
| [caching](services/caching.mt) | A cache and a counter wrapped around any source |

## Notebooks

Open one with `monty notebook`, or write it as a page with `monty export`.

| Notebook | What it does |
|---|---|
| [boiling_point](notebooks/boiling_point.mt) | Fits Forbes's 1857 readings and finds the one that is off |
| [expression](notebooks/expression.mt) | Finds the genes that answer to a treatment, on synthetic counts |

## The language

| Program | What it does |
|---|---|
| [properties](language/properties.mt) | Tests that make up their own data and shrink what fails |
| [calculator](language/calculator.mt) | Arithmetic by precedence climbing |
| [routes](language/routes.mt) | The quickest way across a railway map |
| [sudoku](language/sudoku.mt) | A solver that backs out of a wrong guess |
| [mandelbrot](language/mandelbrot.mt) | The set, drawn as a stream of rows |
| [life](language/life.mt) | Conway's Life on a board with no edges |
