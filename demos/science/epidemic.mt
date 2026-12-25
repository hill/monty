# Flu in a boarding school, with made-up numbers. The model starts out unsure of how the flu
# spreads, and the first days of the outbreak narrow it down.
# Run: monty run demos/science/epidemic.mt

# Made up. How many of the boys are ill in bed on each day.
let boys = 600
let in_bed = [2, 6, 19, 58, 150, 232, 221, 190, 140, 95, 55, 27, 12, 5]

type Outbreak = {
  spread: Dist[num],
  recovery: Dist[num],
}

## The boys ill on each day. Each step is a quarter of a day.
fn course(o: Outbreak, days: num) -> Dist[num][] {
  let ill = o.spread * 0 + 1
  let well = boys - ill
  let out = [ill]
  for _ in range(days - 1) {
    for _ in range(4) {
      let caught = o.spread * well * ill / boys / 4
      let recovered = o.recovery * ill / 4
      well = well - caught
      ill = ill + caught - recovered
    }
    out.push(ill)
  }
  return out
}

let before: Outbreak = {spread: 1 to 4, recovery: 0.3 to 0.8}

## What the counts up to a day say about the outbreak.
fn learn(prior: Outbreak, seen: num[]) -> Outbreak {
  let expected = course(prior, len(seen))
  let evidence = range(len(seen)).map(fn(i: num) => observe(expected[i], seen[i], sd: 10 + seen[i] * 0.2))
  let all = evidence.drop(1).reduce(fn(a: Dist[bool], b: Dist[bool]) => a and b, evidence[0])
  return {spread: prior.spread | all, recovery: prior.recovery | all}
}

fn reach(o: Outbreak) -> Dist[num] => o.spread / o.recovery

fn main() {
  print("each boy infects:")
  print("  before any data  ${round(mean(reach(before)), 1)}, give or take ${round(sd(reach(before)), 1)}")
  for days in [4, 7, 14] {
    let now = learn(before, in_bed.take(days))
    print("  after ${str(days).pad_start(2)} days    ${round(mean(reach(now)), 1)}, give or take ${round(sd(reach(now)), 1)}")
  }
}

test "nobody falls ill when nothing spreads" {
  let quiet: Outbreak = {spread: (1 to 2) * 0, recovery: 0.4 to 0.6}
  assert course(quiet, 5).pairs().all(fn(w) => mean(w[1]) < mean(w[0]))
}

test "data narrows the estimate" {
  let after = learn(before, in_bed)
  assert sd(reach(after)) < sd(reach(before)) / 2
}
