---
title: Media
summary: Images, audio and video as values with extent.
order: 7
---

Use `image`, `audio`, and `video` to open media files. Relative paths resolve
against the current working directory.

```monty
let photo = image("examples/bus.jpg")
print(photo)
```

```text
<image bus.jpg>
```

## What to install

Run `monty setup` (which requires `uv`) to install the local models for object
detection, OCR, similarity scoring, and transcription. Each model downloads
its weights the first time you run it. The `describe` and `ask` methods
require a local model server such as Ollama or any server that supports the
OpenAI API. Working with videos or slicing audio files requires ffmpeg.

Monty uses YOLO-World for object detection, Apple's Vision framework for OCR,
MobileCLIP for image-text similarity, and Whisper for audio transcription. It
automatically checks the default ports for Ollama and llama.cpp. Set
`MONTY_VLM_URL` and `MONTY_VLM` to select a different server and model.

Set `MONTY_FAKE=1` to replace all models with synthetic stub responses. This
lets you run and test media programs without installing any models.

Monty caches every model response keyed by the exact input content. Running
the same query a second time returns the cached result without calling the
model again.

## Searching a picture

`find` returns a list of detected regions. Each region includes a bounding
box, a `label`, and a `score`, and prints alongside the name of the model that
produced it.

```monty
let photo = image("examples/bus.jpg")
for r in photo.find("bus") {
  print(r)
}
```

Each region is a view into the original image. It keeps its coordinates in the
source image, and you can inspect or crop directly to it.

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

`count` returns a `Dist[num]` because object counts from a model are
estimates rather than exact facts. When making a decision from a count, check
a probability threshold rather than assuming a single integer is exact.

Raw detection scores only rank candidate boxes; they are not true
probabilities. Both `count` and `"bus" in photo` require calibrated
probabilities and therefore refuse to run with an uncalibrated detector.
YOLO-World (installed by `monty setup`) is not calibrated out of the box. To
use it with `count` or `in`, label a set of your own images, fit a curve
that maps raw scores to probabilities, and wrap `Model` in a layer as shown
below.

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

`describe` returns a short caption, and the `~` operator returns a similarity
score between -1 and 1 comparing an image with a text phrase.

```monty
let photo = image("examples/bus.jpg")
let score = photo ~ "a street scene"
print(score >= -1 and score <= 1)
```

```text
true
```

## Typed extraction

`ask` sends a record type to the model as a schema and validates the response
against that type. See [types](/docs/types) for the constraints that a type
can express.

```monty
type Sign = {text: str, colour: str in ["red", "green", "blue", "other"]}

let photo = image("examples/bus.jpg")
let sign, issues = photo.ask(Sign) as Sign
```

Capturing `issues` in the second variable prevents a failed validation (for
example, from a blurry photo) from stopping the program. A two-variable `let`
binding always uses `as` rather than `as?`.

## Audio and video have a timeline

An audio slice remembers its offset in the original recording. Call
`duration()` to get its length, and read `start` to get the timestamp where it
begins.

```monty
let call = audio("examples/call.m4a")
print(call[10s:45s])
```

`text()` returns a `Transcript` whose timestamps are measured from the start
of the file. You can pass the durations returned by `find` directly to slice
the audio, or read `words` to inspect each word's `start` and `end` times.

```monty
let call = audio("examples/call.m4a")
let words = call.text()
print(words.find("pricing"))
```

On a video, `frames` extracts still images at a given interval, and `find`
returns clips covering the time ranges in which the query appears.

```monty
let film = video("examples/street.mp4")
for clip in film.find("bus", every: 2s) {
  print(clip.start, clip.score)
}
```

## Your own model

Every model call on this page goes through the built-in `Model` service. You
can replace it with a custom layer to return fixed answers in tests or to
integrate your own model.

```monty
layer Reader: Model {
  fn read(picture) => "sample 12, ${picture.width} pixels wide"
}

provide Reader {
  print(image("examples/note.png").text())
}
```

To swap out the installed models globally across every program that you run,
set `MONTY_WORKER` to a custom worker command. See `docs/rust.md` in the
repository for the protocol that the worker reads and writes.

## The exact half

Every operation above relies on a model and therefore produces an estimate. By
contrast, an image's dimensions and pixel colours are exact measurements with
no uncertainty. Read [Pixels](/docs/pixels) for `img.width`, `img[x, y]`,
`Colour`, and comparing images within a chosen tolerance.
