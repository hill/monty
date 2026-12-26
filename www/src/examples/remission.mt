# Did 6-mercaptopurine keep children with leukaemia in remission?
# Weeks in remission, from Freireich and others, Blood 21 (1963). A + marks a
# patient still in remission when last seen.

use "plot"
use "stats"

let on_drug = "6 6 6 6+ 7 9+ 10 10+ 11+ 13 16 17+ 19+ 20+ 22 23 25+ 32+ 32+ 34+ 35+"
let on_placebo = "1 1 2 2 3 4 4 5 5 8 8 8 8 11 11 12 12 15 17 22 23"

fn patients(arm: str, times: str) -> {weeks: num, relapsed: bool, arm: str}[] {
  return times.words().map(fn(w: str) => {weeks: num(w.replace("+", "")), relapsed: not w.ends_with("+"), arm: arm})
}

let trial = Table(patients("drug", on_drug) + patients("placebo", on_placebo))
let compared = stats.log_rank(trial.weeks, trial.relapsed, trial.arm == "drug")
let risk = stats.ratios(stats.cox("weeks", "relapsed", trial).terms)[0]

print("log-rank p = ${compared.p}")
print("a patient on placebo relapses at ${round(risk.ratio, 1)} times the rate, from ${round(risk.low, 1)} to ${round(risk.high, 1)}")

let drug = trial[trial.arm == "drug"]
let placebo = trial[trial.arm == "placebo"]
let a = stats.kaplan_meier(drug.weeks, drug.relapsed)
let b = stats.kaplan_meier(placebo.weeks, placebo.relapsed)
let arms = ["drug"] + a.time.map(fn(_: num) => "drug") + ["placebo"] + b.time.map(fn(_: num) => "placebo")

plot.line([0] + a.time + [0] + b.time, [1] + a.survival + [1] + b.survival, by: arms, steps: true, x_label: "weeks", y_label: "still in remission")
