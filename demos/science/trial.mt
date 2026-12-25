# A clinical trial of 6-mercaptopurine in acute leukaemia. Did the drug keep
# patients in remission, and for how much longer?
# Run: monty run demos/science/trial.mt [curve.svg]

use "plot"
use "stats"
use "sys"

type Patient = {
  weeks: num,
  relapsed: bool,
  arm: str,
}

# Weeks in remission, from Freireich and others, Blood 21 (1963). A patient
# marked with + was still in remission when last seen.
let on_drug = "6 6 6 6+ 7 9+ 10 10+ 11+ 13 16 17+ 19+ 20+ 22 23 25+ 32+ 32+ 34+ 35+"
let on_placebo = "1 1 2 2 3 4 4 5 5 8 8 8 8 11 11 12 12 15 17 22 23"

fn patients(arm: str, times: str) -> Patient[] {
  return times.words().map(fn(w: str) -> Patient => {weeks: num(w.replace("+", "")), relapsed: not w.ends_with("+"), arm: arm})
}

let trial: Table[Patient] = Table(patients("drug", on_drug) + patients("placebo", on_placebo))

fn curve(arm: str) -> stats.Survival {
  let rows = trial[trial.arm == arm]
  return stats.kaplan_meier(rows.weeks, rows.relapsed)
}

fn chart() -> plot.Plot {
  let drug = curve("drug")
  let placebo = curve("placebo")
  let arms = range(len(drug.time) + len(placebo.time) + 2).map(fn(i: num) => if i <= len(drug.time) { "drug" } else { "placebo" })
  return plot.line([0] + drug.time + [0] + placebo.time, [1] + drug.survival + [1] + placebo.survival, by: arms, steps: true, title: "Remission in acute leukaemia", x_label: "weeks", y_label: "still in remission")
}

fn main() {
  for arm in ["drug", "placebo"] {
    print("${arm}: median remission ${curve(arm).median} weeks")
  }
  let compared = stats.log_rank(trial.weeks, trial.relapsed, trial.arm == "drug")
  print("log-rank p = ${compared.p}")
  let model = stats.cox("weeks", "relapsed", trial)
  let risk = stats.ratios(model.terms)[0]
  print("${risk.name}: hazard ratio ${round(risk.ratio, 2)}, from ${round(risk.low, 2)} to ${round(risk.high, 2)}")
  print(chart())
  for path in sys.args() {
    chart().save(path)
  }
}

test "the medians published for the trial" {
  assert curve("drug").median == 23
  assert curve("placebo").median == 8
}

test "placebo raises the hazard about fivefold" {
  let model = stats.cox("weeks", "relapsed", trial)
  assert model.terms[0].name == "arm[placebo]"
  assert model.terms[0].estimate near 1.5721 within 0.0001
}
