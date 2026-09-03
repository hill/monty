# Sort a folder of photos into folders named for what is in them.
# Run: just run examples/inbox/sort.mt
use "sys"

type Guess = {
  label: str,
  score: num,
}
type Filed = {
  dest: str,
  label: str,
  score: num,
  source: str,
}

## Where a photo goes when nothing matches it well. A wrong folder is
## worse than no folder, because nobody thinks to look in a folder they
## did not expect.
let UNSURE = "unsorted"

## Similarity runs from -1 to 1 and the top of a weak field is still
## weak, so the winner has to clear a bar as well as come first.
let FLOOR = 0.1

## The best of a scored field, or [UNSURE] when the best is not good
## enough. Split from [classify] so the rule can be tested without a
## model behind it.
fn pick(scored: Guess[]) -> Guess {
  match scored.max_by(fn(g: Guess) => g.score) {
    missing => {
      return {label: UNSURE, score: 0}
    }
    g       => {
      if g.score >= FLOOR {
        return g
      }
      return {label: UNSURE, score: g.score}
    }
  }
}

## What [img] looks most like out of [labels]. A similarity score only
## means anything next to another one, so every label is scored before
## one is chosen.
fn classify(img: Image, labels: str[]) -> Guess {
  return pick(labels.map(fn(l: str) -> Guess => {label: l, score: img ~ l}))
}

## The last segment of a path.
fn basename(path: str) -> str {
  return path.split("/").last() ?? path
}

## A free path under [dir] for a photo called [name]. Two cameras
## produce IMG_0001.jpg sooner or later, and a move that overwrites one
## with the other loses a photo silently.
fn free_path(dir: str, name: str) -> str {
  if not sys.exists("${dir}/${name}") {
    return "${dir}/${name}"
  }
  for n in range(2, 1000) {
    if not sys.exists("${dir}/${n}-${name}") {
      return "${dir}/${n}-${name}"
    }
  }
  fail("999 photos already called ${name} in ${dir}")
}

## Move one photo out of the inbox and into its folder under [root].
fn file_one(path: str, root: str, labels: str[]) -> Filed {
  let guess = classify(image(path), labels)
  let dir = "${root}/${guess.label}"
  sys.mkdir(dir)
  let dest = free_path(dir, basename(path))
  sys.move(path, dest)
  return {dest: dest, label: guess.label, score: guess.score, source: path}
}

## Everything sitting in [inbox] right now, filed and reported. Runs once
## and returns, which is what a cron job or a manual tidy-up wants.
fn sweep(inbox: str, root: str, labels: str[]) -> Filed[] {
  let filed = []
  for path in files("${inbox}/*.jpg") {
    filed = filed + [file_one(path, root, labels)]
  }
  return filed
}

## The same job, but it never returns. [watch] yields a path each time
## one appears, so a photo dropped in the folder is filed as it lands.
fn follow(inbox: str, root: str, labels: str[]) -> Stream[Filed] {
  for path in watch("${inbox}/*.jpg") {
    yield file_one(path, root, labels)
  }
}

## How many photos landed in each folder, biggest first.
fn tally(rows: Filed[]) -> {label: str, n: num}[] {
  let counts: Map[str, num] = Map()
  for r in rows {
    counts[r.label] = (counts.get(r.label) ?? 0) + 1
  }
  let out = counts.keys().map(fn(l: str) => {label: l, n: counts[l]})
  # Negating the key is how you sort downwards. `reverse` would do it too
  # and would undo the stable tie order along the way.
  return out.sort(by: fn(c: {label: str, n: num}) => 0 - c.n)
}

## A record of what moved where, so a bad run can be undone by hand.
## Written next to the sorted photos rather than into them, because it is
## not a photo and should not be swept up by the next glob.
fn manifest(rows: Filed[], path: str) {
  let lines = rows.map(fn(r: Filed) => "${r.source}\t${r.dest}\t${r.label}\t${round(r.score, 4)}")
  sys.write(path, lines.join("\n"))
}

test "the best guess wins when it clears the floor" {
  assert pick([{label: "cat", score: 0.2}, {label: "dog", score: 0.9}]) == {label: "dog", score: 0.9}
}

test "a weak field goes to the unsorted pile" {
  let weak = pick([{label: "cat", score: 0.02}, {label: "dog", score: 0.09}])
  assert weak.label == UNSURE
  # The score is kept even when the label is not, so a run can be
  # reviewed by how close it came.
  assert weak.score == 0.09
}

test "nothing to choose from is unsorted, not a crash" {
  assert pick([]) == {label: UNSURE, score: 0}
}

test "the floor is a floor, not a fence" {
  assert pick([{label: "cat", score: FLOOR}]).label == "cat"
}

test "a name is the last segment, and a bare name is already one" {
  assert basename("/a/b/c.jpg") == "c.jpg"
  assert basename("c.jpg") == "c.jpg"
}

test "a taken name gets a number in front of it" {
  sys.sh("rm -rf /tmp/monty-inbox-test")
  assert free_path("/tmp/monty-inbox-test", "a.jpg") == "/tmp/monty-inbox-test/a.jpg"
  sys.write("/tmp/monty-inbox-test/a.jpg", "one")
  assert free_path("/tmp/monty-inbox-test", "a.jpg") == "/tmp/monty-inbox-test/2-a.jpg"
  sys.write("/tmp/monty-inbox-test/2-a.jpg", "two")
  assert free_path("/tmp/monty-inbox-test", "a.jpg") == "/tmp/monty-inbox-test/3-a.jpg"
  sys.sh("rm -rf /tmp/monty-inbox-test")
}

fn row(name: str, label: str) -> Filed {
  return {dest: "s/${label}/${name}", label: label, score: 0.5, source: "in/${name}"}
}

test "the tally counts each folder and puts the fullest first" {
  let rows = [row("1.jpg", "receipt"), row("2.jpg", "landscape"), row("3.jpg", "receipt")]
  assert tally(rows) == [{label: "receipt", n: 2}, {label: "landscape", n: 1}]
}

test "nothing filed tallies to nothing" {
  let none: Filed[] = []
  assert tally(none) == []
}
