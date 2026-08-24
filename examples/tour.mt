# Learn monty in ten minutes.
#
# Run it: just run examples/tour.monty
# Part 1 needs nothing installed. Part 2 wants `uv sync --extra media`
# and ffmpeg. The describe/ask section at the end also wants Ollama,
# so it ships commented out.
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

# `missing` is the failure value. No exceptions for absent data.
let nothing = missing
print(nothing == missing)

# ---- Part 2: distributions, the heart of the language --------------

# A distribution is a value, same as a number.
let die = choice([1, 2, 3, 4, 5, 6])
let height = gauss(170, 10)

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

# ---- Part 3: media are native values -------------------------------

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

# Counting is a distribution, built from the detector's confidences.
# Perception and gauss() are the same kind of value, so everything
# from part 2 applies.
let crowd = photo.count("person")
hist(crowd)
if (crowd >= 3) @ 0.8 {
  print("busy scene")
}

# `in` asks whether something appears, and answers with evidence.
print("bus in photo:", "bus" in photo)

# A region is an image, so you can zoom in and keep going.
let closest = photo[people[0]]
print(closest ~ "a person walking")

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

# ---- Part 4: with Ollama running (uncomment to try) ----------------

# describe() and ask() go through a local vision model.
# Setup: brew install ollama, then ollama pull qwen3-vl:4b
#
# print(photo.describe())
# print(photo.ask("what colour is the bus?"))
#
# Pass a record and the shape becomes the schema. Fields the model
# cannot read come back as missing.
#
# let receipt = image("examples/receipt.jpg")
# let r = receipt.ask({total: "num", vendor: "str"})
# print(r.vendor, r.total)

print("tour done")
