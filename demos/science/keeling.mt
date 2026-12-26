# Carbon dioxide on Mauna Loa, week by week from 1958 to 2001. Is it rising
# faster, is the yearly swing growing, and how far ahead can the curve see?
# Run: monty run demos/science/keeling.mt [curve.svg]

use "csv"
use "date"
use "math"
use "plot"
use "stats"
use "sys"

# Keeling and Whorf (2004), Carbon Dioxide Information Analysis Center, in
# the public domain. Parts per million by volume. Some weeks have no reading.
type Week = {
  date: str,
  co2: num?,
}

type Reading = {
  year: num,
  co2: num,
}

type Swing = {
  year: num,
  ppm: num,
}

fn load() -> Table[Reading] {
  let weeks = csv.typed(beside("../../examples/data/mauna_loa.csv"), {co2: "num?"}) as Table[Week]
  let seen = weeks[weeks.co2 != missing]
  return Table({year: seen.date.map(fn(d) => date.decimal(date.parse(d))), co2: seen.co2})
}

## A bending trend and a yearly wave. Time runs from [start], so the
## coefficient of `t` is how fast the trend rises in that year.
fn design(year: Column[num], start: num) {
  let t = year - start
  let turn = year * math.tau
  return Table({
    t: t,
    bend: t ** 2,
    sin1: math.sin(turn),
    cos1: math.cos(turn),
    sin2: math.sin(turn * 2),
    cos2: math.cos(turn * 2),
  })
}

fn fit(r: Table[Reading], start: num, lags: num = 0) -> stats.LinearModel {
  return stats.ols(r.co2, design(r.year, start), lags: lags)
}

## The lags that take in a year of neighbours.
let year_of_weeks = 52

## How far the curve moves within each full year, once the trend is gone.
fn swings(r: Table[Reading]) -> Table[Swing] {
  let model = stats.ols(r.co2, {t: r.year - 1980, bend: (r.year - 1980) ** 2})
  let flat = Table({year: floor(r.year), ppm: model.residuals})
  let years = flat.group_by(fn(w) => w.year)
  let full = years.keys().filter(fn(y) => len(years[y]) >= 48)
  return Table(full.map(fn(y) => {year: y, ppm: stats.quantile(years[y].ppm, 0.95) - stats.quantile(years[y].ppm, 0.05)}))
}

## The share of the readings after a year that a 95% interval holds, when the
## curve is fitted only to what came before.
fn foresight(r: Table[Reading], until: num, years: num) -> num {
  let model = fit(r[r.year < until], until)
  let ahead = r[r.year >= until and r.year < until + years]
  let said = stats.predict(model, design(ahead.year, until), single: true)
  return (ahead.co2 > said.low and ahead.co2 < said.high).count() / len(ahead)
}

fn show(t: stats.Term, places: num = 2) -> str {
  return "${round(t.estimate, places)}, from ${round(t.low, places)} to ${round(t.high, places)}"
}

fn main() {
  let r = load()
  print("${len(r)} weekly readings, from ${floor(r.year[0])} to ${floor(r.year[-1])}")

  let naive = fit(r, 1980)
  print("each week resembles the last, by ${round(naive.autocorrelation, 2)}")
  for year in [1960, 2000] {
    let rate = stats.term(fit(r, year, lags: year_of_weeks).terms, "t")
    print("rise in ${year}, ppm a year: ${show(rate)}")
  }
  let careful = fit(r, 1980, lags: year_of_weeks)
  let grew = stats.term(careful.terms, "bend").se / stats.term(naive.terms, "bend").se
  print("errors that ignore the resemblance are ${round(grew, 1)} times too small")

  let s = swings(r)
  let trend = stats.term(stats.ols("ppm", s).terms, "year")
  print("the yearly swing grows by ${show(trend, 3)} ppm a year")

  for years in [1, 5, 10] {
    print("fitted before 1991, 95% intervals hold ${round(foresight(r, 1991, years) * 100)}% of the weeks up to ${1991 + years}")
  }

  let chart = plot.line(r.year, r.co2, title: "Mauna Loa", y_label: "CO2, ppm")
  print(chart)
  for path in sys.args() {
    chart.save(path)
  }
}

test "the weeks with no reading are left out" {
  assert len(load()) == 2225
}

test "the rise is faster at the end, beyond any doubt" {
  let r = load()
  let early = stats.term(fit(r, 1960, lags: year_of_weeks).terms, "t")
  let late = stats.term(fit(r, 2000, lags: year_of_weeks).terms, "t")
  # statsmodels, with a Newey-West covariance over 52 weeks.
  assert early.high near 0.92797598
  assert late.low near 1.75172754
}

test "neighbouring weeks make the usual errors too small" {
  let r = load()
  let naive = fit(r, 1980)
  let careful = fit(r, 1980, lags: year_of_weeks)
  assert naive.autocorrelation > 0.8
  assert stats.term(careful.terms, "bend").se > stats.term(naive.terms, "bend").se * 5
}

test "a curve sees less the further it looks" {
  let r = load()
  assert foresight(r, 1991, 1) > foresight(r, 1991, 10)
  assert foresight(r, 1991, 10) < 0.1
}
