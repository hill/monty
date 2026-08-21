# Watch a street video and reason about what it saw.
# Wants: uv sync --extra media, ffmpeg
# Run: just run examples/street.monty

let vid = video("examples/street.mp4")

for clip in vid.find("bus") {
  print(clip)
}

# Counting people in a frame is a distribution, so ask probabilistic questions.
let people = vid.frames(every: 1s)[0].count("person")
hist(people)
if (people >= 3) @ 0.8 {
  print("the street is probably busy")
}

# A region is an image, so you can look closer at a detection.
let frame = vid.frames(every: 1s)[0]
let hits = frame.find("person") @ 0.5
print("closest look:", frame[hits[0]] ~ "a person walking")
