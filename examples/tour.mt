# Learn monty in ten minutes.
#
# Run it: just run examples/tour.mt
# The first three parts need nothing installed. Part 4 wants `monty setup`
# and ffmpeg. The describe/ask section at the end also wants Ollama,
# so it ships commented out. MONTY_FAKE=1 answers for every model.
#
# The pitch. Languages give strings native search, slice and compare.
# monty gives images, audio and video the same treatment, and because
# perception is uncertain, probability distributions are native values
# with rules about how you may use them.

# ---- Part 1: the ordinary bits -------------------------------------

# Numbers, strings, bools, lists, records. `let` declares.
let n = 3
let name = "monty"
let xs = [1, 2, 3]
let user = {name: "tom", admin: true}

print(name, "has", len(xs), "items and user", user.name)

# monty is statically typed. Parameters need annotations, everything
# else is inferred, and the whole file is checked before it runs.
# Functions close over their environment. `return` is explicit.
fn double(x: num) {
  return x * 2
}
print(xs.map(double))

# Control flow is if/else and for. Conditions must be real bools.
for x in xs {
  if x > 1 {
    print("big:", x)
  }
}

# Durations are literal values, written with a trailing s.
let clip_length = 90s
print(clip_length + 30s)

# `missing` is absence, not failure. Absence is a value that flows
# through a program; failure stops it. `??` supplies a default.
let nothing = missing
print("absent:", nothing == missing, "with a default:", nothing ?? 0)

# f-strings interpolate any expression. Strings insert raw and every
# other value uses its canonical presentation, so there is no format
# language to learn.
print("${name} has ${len(xs)} items, doubled to ${xs.map(double)}")

# Parameters take defaults and callers may name any argument.
fn greet(who: str, greeting: str = "hello") -> str {
  return "${greeting}, ${who}"
}
print(greet("tom"), "/", greet("tom", greeting: "hi"))

# Destructuring works in let, in parameters and in for loops.
let {name: user_name, admin} = user
print("destructured:", user_name, admin)

# Functions and type aliases take type parameters.
fn first_of[T](items: T[]) -> T {
  return items[0]
}
print(first_of(xs), first_of(["a", "b"]))

# ---- Part 2: the type is the schema --------------------------------

# A type carries the rules: literal choices, `where` constraints and
# defaults. Untyped data enters through one door, `as`.
type Currency = "USD" or "AUD" or "EUR"

type Order = {
  currency: Currency = "USD",
  customer: str where len(it) >= 1,
  id: str,
  total: num where it >= 0,
}

let export = json_text("[\n  {\"id\": \"a-1\", \"customer\": \"Nadia\", \"total\": 129.5, \"currency\": \"AUD\"},\n  {\"id\": \"a-2\", \"customer\": \"\", \"total\": -3}\n]")

# Binding the issues is what stops a bad row from ending the program.
# Drop the second name and it raises instead.
let orders, issues = export as Order[]
for o in orders {
  print("${o.id}: ${o.customer} owes ${o.total} ${o.currency}")
}
for issue in issues {
  print("rejected ${issue.path}: ${issue.message}")
}

# ---- Part 3: distributions, the heart of the language --------------

# A distribution is a value, same as a number.
let die = choice([1, 2, 3, 4, 5, 6])
let height = gauss(170, 10)

# An estimate you state is a distribution too. `a to b` spans a 90%
# interval, lognormal when both ends are positive, so a commute is
# never negative.
let commute = 20 to 40
print("p(commute over 35 min):", p(commute > 35))

# Arithmetic lifts automatically. This is a distribution over sums.
let two_dice = die + choice([1, 2, 3, 4, 5, 6])
print("mean:", mean(two_dice), "sd:", sd(two_dice))
hist(two_dice)

# Reusing a variable stays correlated, so this is exactly zero.
print("d - d has sd", sd(height - height))

# Comparing a distribution gives evidence, not a bool.
let tall = height > 180
print("p(tall):", p(tall))

# So this is a TYPE error, caught before the program runs:
#   if tall { ... }
# error: branching on a distribution (Dist[bool]) without a confidence level
#
# You must say how sure you need to be. `@` collapses evidence
# to a bool by asking if the probability clears the bar.
if (height > 140) @ 0.99 {
  print("almost surely over 140")
}

# Condition a distribution with |, and write conditional probability as p(x | y).
print("mean height given tall:", mean(height | tall))
print("p(very tall | tall):", p(height > 190 | tall))

# ---- Part 4: media are native values -------------------------------

# Load media like you would make any other value.
let photo = image("examples/bus.jpg")
let note = image("examples/note.png")
let call = audio("examples/call.m4a")
let street = video("examples/street.mp4")

# Reading text out of an image is one call.
print(note.text())

# ~ is semantic similarity, a number between about 0 and 1.
print("looks like a roadmap:", note ~ "a roadmap planning note")
print("looks like a dog:    ", note ~ "a photo of a dog")

# find() returns regions. Each carries evidence and provenance,
# because a detector guessed, and the language will not let you
# forget that.
let people = photo.find("person")
print(people)

# Evidence filters with the same @ as before.
print(len(people @ 0.5), "confident hits")

# A score ranks the hits. It is not the probability that a hit is right,
# because this detector was never measured against that. Counting needs
# probabilities, so a layer has to say how a score maps to one. The curve
# here is MADE UP for the tour. You would fit yours to labelled pictures.
layer Calibrated: Model {
  fn detect(picture, query) {
    let raw = Model.detect(picture, query)
    let found = raw.found.map(fn(hit) => {...hit, score: hit.score * hit.score})
    return {found: found, calibrated: true}
  }
}

# Now a count is a distribution. Perception and gauss() are the same kind
# of value, so everything from part 3 applies.
provide Calibrated {
  let crowd = photo.count("person")
  hist(crowd)
  if (crowd >= 3) @ 0.8 {
    print("busy scene")
  }

  # `in` asks whether something appears, and answers with evidence.
  print("bus in photo:", "bus" in photo)
}

# A region is an image, so you can zoom in and keep going.
let closest = photo[people[0]]
print(closest ~ "a person walking")

# Underneath all of that is the exact layer, where nothing is a
# judgement. A model is unsure what it found; where it found it, how big
# it is and what colour its pixels are do not need a model at all.
print(photo.width, photo.height)
print(closest.x, closest.y, closest.width, closest.height)
print("top left pixel:", closest[0, 0])

# Counting exact values is tally(), which is hist() for facts.
let chart = image("examples/chart.ppm")
for {value, count} in chart.pixels().tally() {
  print(" ", value, count)
}

# Two renders compare with a stated tolerance, which is how a test says
# "close enough". Colours have no default: anti-aliasing has no size the
# language can know.
print(chart[0, 0] near colour("#e9e6f4") within 2)
print(chart near chart[0:8, 0:6] within 0)

# Audio transcribes with word timestamps, so find() answers "when".
print(call.text())
print("budget mentioned at:", call.find("budget"))
if "next steps" in call {
  print("the call had next steps")
}

# Audio and video slice by time.
print(call[1s:3s])

# Video find() returns clips, the moments where the thing appears.
for c in street.find("bus") {
  print(c)
}

# Everything above hit a model at most once. Results are cached by
# content hash, so running this file again is nearly instant.

# ---- Part 5: with Ollama running (uncomment to try) ----------------

# describe() and ask() go through a local vision model.
# Setup: brew install ollama, then ollama pull qwen3-vl:4b
#
# print(photo.describe())
# print(photo.ask("what colour is the bus?"))
#
# Pass a type and it becomes the schema the model must answer: enums,
# bounds and required fields travel, and the reply is validated.
#
# let r = image("examples/receipt.jpg").ask(Order) as Order
# print(r.customer, r.total)

# There is more than fits in a tour. See examples/streams.mt for lazy
# sequences and generators, examples/ffi.mt for calling C, and
# docs/ for the design notes behind each piece.

print("tour done")
