# How long did South Australian operational demand stay below zero on Christmas Day?
# Run: monty run demos/science/aemo.mt [christmas.html] [christmas.svg]

use "csv"
use "plot"
use "sys"

# AEMO NEMWeb ACTUAL_DAILY, SA1 OPERATIONAL_DEMAND, as first published.
# https://www.nemweb.com.au/Reports/ARCHIVE/Operational_Demand/ACTUAL_DAILY/
# Take Dec 24 and 25 trading days. Add half an hour to NEM interval ends
# for Adelaide daylight time, keeping 00:30 through 24:00 on Dec 25.
# Each MW value averages the preceding half-hour. A negative reading
# does not mean households consumed negative electricity.
type Reading = {
  year: str,
  hour: num,
  mw: num,
}

let data = csv.typed(beside("../../examples/data/aemo_christmas.csv"), {hour: "num", mw: "num"}) as Table[Reading]

fn clock(hour: num) -> str {
  let minutes = if hour == floor(hour) { "00" } else { "30" }
  return "${floor(hour)}:${minutes}"
}

fn summary(year: str) {
  let day = data[data.year == year]
  assert day.hour.list() == range(1, 49).map(fn(i: num) => i / 2)
  let low = day.mw.list().sort()[0]
  let times = day[day.mw == low].hour.list().map(clock)
  return {low: low, times: times, negative: (day.mw < 0).count()}
}

fn main() {
  for year in data.year.list().unique() {
    let s = summary(year)
    let ends = s.times.join(", ")
    print("${year} minimum ${s.low} MW ending at ${ends} Adelaide time")
    print("${s.negative} negative half-hours (${s.negative / 2} hours)")
  }

  let chart = plot.line(data.hour, data.mw, by: data.year.list(), title: "Christmas Day in South Australia", x_label: "Interval end (Adelaide hour)", y_label: "Operational demand (MW)")
  print(chart)
  for path in sys.args() {
    if path.ends_with(".html") {
      chart.interactive().save(path)
    } else {
      chart.save(path)
    }
  }
}

test "both intervals tied at the 2025 minimum are kept" {
  let s = summary("2025")
  assert s.low == -263
  assert s.times == ["14:00", "14:30"]
  assert s.negative == 9
}

test "the 2026 minimum was higher with as many intervals below zero" {
  let s = summary("2026")
  assert s.low - summary("2025").low == 88
  assert s.times == ["14:30"]
  assert s.negative == 9
}
