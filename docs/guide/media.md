---
title: Media
summary: Images, audio and video as values with extent.
order: 7
---

`image`, `audio` and `video` open a file. The path resolves against the working
directory.

```monty
let photo = image("examples/bus.jpg")
print(photo)
```

```text
<image bus.jpg>
```

## What to install

`monty setup` installs the models that find, read and listen. It needs `uv`, and
each model downloads its weights the first time you use it. `describe` and `ask`
want a model server on your machine, either Ollama or anything that speaks the
OpenAI API. Videos and slices of sound need ffmpeg.

Finding uses YOLO-World, reading uses Apple's Vision framework, likeness uses
MobileCLIP and listening uses Whisper. Ollama and llama.cpp are found on their
usual ports. `MONTY_VLM_URL` and `MONTY_VLM` name another server and its model.

`MONTY_FAKE=1` answers for every model with something made up, so you can try a
program with none of this installed.

Every answer is kept by the content that was read, so a second run asks nothing.

## Searching a picture

`find` returns regions. Every region has a box, a `label` and a `score`, and it
prints with the name of the model that found it.

```monty
let photo = image("examples/bus.jpg")
for r in photo.find("bus") {
  print(r)
}
```

A region is a view into the picture, so it keeps its source coordinates and
you can crop to it.

```monty
let photo = image("examples/bus.jpg")
let hits = photo.find("bus")
print(len(hits) >= 1)
```

```text
true
```

```monty
let photo = image("examples/bus.jpg")
let sure = photo.find("person") @ 0.5
for r in sure {
  print(r.label, r.width, r.height)
}
```

## Counting is uncertain

`count` returns a `Dist[num]`, because a model counting is an estimate. Ask for
the probability rather than the number when the decision matters.

A score only ranks the hits. `count` and `"bus" in photo` need the probability
that each hit is right, so both refuse a detector that is not calibrated. YOLO,
the one `monty setup` installs, is not. To calibrate it, label some pictures of
your own, fit a curve from score to probability, and provide it as a layer.

```monty
# This curve is made up. Fit yours to labelled pictures.
fn chance(score: num) -> num => score * score

layer Calibrated: Model {
  fn detect(picture, query) {
    let raw = Model.detect(picture, query)
    let found = raw.found.map(fn(hit) => {...hit, score: chance(hit.score)})
    return {found: found, calibrated: true}
  }
}

let photo = image("examples/bus.jpg")
provide Calibrated {
  if (photo.count("person") >= 2) @ 0.7 {
    print("a crowd")
  }
}
```

## Reading text and describing

```monty
let photo = image("examples/bus.jpg")
print(photo.text())
```

`describe` gives a sentence, and `~` scores how alike an image and a phrase
are, between minus one and one.

```monty
let photo = image("examples/bus.jpg")
let score = photo ~ "a street scene"
print(score >= -1 and score <= 1)
```

```text
true
```

## Typed extraction

`ask` sends a record type to the model as a schema and validates the answer
against it. See [types](/docs/types) for what a type carries.

```monty
type Sign = {text: str, colour: str in ["red", "green", "blue", "other"]}

let photo = image("examples/bus.jpg")
let sign, issues = photo.ask(Sign) as Sign
```

Binding the issues is what stops an unreadable photo from ending the run. A
two-name `let` always takes `as`, never `as?`.

## Audio and video have a timeline

A slice remembers its offset. `duration()` gives the length, and `start` where a
slice starts.

```monty
let call = audio("examples/call.m4a")
print(call[10s:45s])
```

`text` returns a `Transcript`. Its times count from the start of the file, so
`find` gives durations you can slice the recording with, and `words` gives each
word with its `start` and `end`.

```monty
let call = audio("examples/call.m4a")
let words = call.text()
print(words.find("pricing"))
```

A video has `frames`, which gives stills at an interval. `find` on a video gives
clips, the stretches in which the thing appears.

```monty
let film = video("examples/street.mp4")
for clip in film.find("bus", every: 2s) {
  print(clip.start, clip.score)
}
```

## Your own model

Every question on this page goes through the service `Model`. A test provides
the answers, and an instrument with a model of its own can do the same.

```monty
layer Reader: Model {
  fn read(picture) => "sample 12, ${picture.width} pixels wide"
}

provide Reader {
  print(image("examples/note.png").text())
}
```

`MONTY_WORKER` names a command that answers for the installed models instead, for
every program you run. `docs/rust.md` in the repository describes what it reads and
writes.

## The exact half

Everything above asks a model, so all of it is a judgement. An image also has an
extent, and every pixel in it has a colour,
and none of that is uncertain. [Pixels](/docs/pixels) covers `img.width`,
`img[x, y]`, `Colour`, and comparing two renders with a stated tolerance.
