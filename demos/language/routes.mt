# The shortest way across a railway map, by Dijkstra's method.
# Run: monty run demos/language/routes.mt

type Line = {
  from: str,
  to: str,
  minutes: num where it > 0,
}

type Route = {
  stops: str[],
  minutes: num,
}

let map: Line[] = [
  {from: "Leeds", to: "York", minutes: 23},
  {from: "Leeds", to: "Sheffield", minutes: 40},
  {from: "York", to: "Doncaster", minutes: 24},
  {from: "Sheffield", to: "Doncaster", minutes: 25},
  {from: "Sheffield", to: "Derby", minutes: 32},
  {from: "Doncaster", to: "Peterborough", minutes: 50},
  {from: "Derby", to: "London", minutes: 92},
  {from: "Peterborough", to: "London", minutes: 47},
]

## The quickest route between two places, or missing when no line joins them.
fn quickest(lines: Line[], from: str, to: str) -> Route? {
  let done = Set([])
  let open: Route[] = [{stops: [from], minutes: 0}]
  while len(open) > 0 {
    open = open.sort(by: fn(r) => r.minutes)
    let best = open[0]
    let here = best.stops[-1]
    open = open.drop(1)
    if here == to {
      return best
    }
    if done.has(here) {
      continue
    }
    done.add(here)
    for line in lines {
      if here != line.from and here != line.to {
        continue
      }
      let next = if here == line.from { line.to } else { line.from }
      if not done.has(next) {
        open.push({stops: best.stops + [next], minutes: best.minutes + line.minutes})
      }
    }
  }
  return missing
}

fn main() {
  let route = quickest(map, "Leeds", "London")
  print(route?.stops?.join(", ") ?? "no way there")
  print("${route?.minutes ?? 0} minutes")
}

test "the quickest way is not the one with the fewest changes" {
  assert quickest(map, "Leeds", "London")?.minutes == 144
  assert quickest(map, "York", "Derby")?.stops == ["York", "Doncaster", "Sheffield", "Derby"]
}

test "nowhere is no distance away, and some places are out of reach" {
  assert quickest(map, "York", "York")?.minutes == 0
  assert quickest(map, "York", "Paris") == missing
}
