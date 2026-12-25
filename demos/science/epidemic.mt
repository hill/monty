# Influenza in a boarding school. The model starts out unsure of how the flu
# spreads, and the first days of the outbreak narrow it down.
# Run: monty run demos/science/epidemic.mt

# Boys confined to bed on each day, out of 763. Anonymous, British Medical
# Journal, 4 March 1978.
let boys = 763
let in_bed = [3, 8, 26, 76, 225, 298, 258, 233, 189, 128, 68, 29, 14, 4]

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
