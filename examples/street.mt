# Watch a street video and reason about what it saw.
# Wants: monty setup, ffmpeg. MONTY_FAKE=1 runs it with no model at all.
# Run: just run examples/street.mt

use "math"

let vid = video("examples/street.mp4")

for clip in vid.find("bus") {
  print(clip)
}

# A region is an image, so you can look closer at a detection. Its score
# only ranks it, and `@` keeps the ones above a line you draw.
let frame = vid.frames(every: 1s)[0]
let hits = frame.find("person") @ 0.5
print("closest look:", frame[hits[0]] ~ "a person walking")

# Counting wants more than a ranking. It wants the probability that each hit
# is right, and this detector never claimed to know. A layer can say how its
# scores map to one. You fit that curve to pictures you labelled yourself.
# The two numbers below are MADE UP for this demo.
fn chance(score: num) -> num => 1 / (1 + math.exp(3 - 8 * score))

layer Calibrated: Model {
  fn detect(picture, query) {
    let raw = Model.detect(picture, query)
    let found = raw.found.map(fn(hit) => {...hit, score: chance(hit.score)})
    return {found: found, calibrated: true}
  }
}

# So now a count is a distribution, and you can ask probabilistic questions.
provide Calibrated {
  let people = frame.count("person")
  hist(people)
  if (people >= 3) @ 0.8 {
    print("the street is probably busy")
  }
}
