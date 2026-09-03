---
title: Media
summary: Images, audio and video as values with extent.
order: 7
---

`image`, `audio` and `video` open a file. Nothing loads until an operation
needs it, and the path resolves against the working directory.

```monty
let photo = image("examples/bus.jpg")
print(photo)
```

```text
<image bus.jpg>
```

## Searching a picture

`find` returns regions, and every region carries its box and the confidence
the model gave it.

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

## Counting is uncertain

`count` returns a `Dist[num]`, because a model counting is an estimate.

```monty
let photo = image("examples/bus.jpg")
let buses = photo.count("bus")
print(buses)
```

Ask for the probability rather than the number when the decision matters.

`count` and `"bus" in photo` turn a detector's confidence into a
probability, which is honest only when the detector is calibrated. YOLO
is not, so both need a provider that says it is, and today only the fake
one used by the tests does. `find` never needs it, since it hands back
the regions with their confidence.

```monty
let photo = image("examples/bus.jpg")
let buses = photo.count("bus")

if (buses > 0) @ 0.9 {
  print("there is a bus")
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

Slicing gives a clip that remembers its offset.

```monty
let call = audio("examples/call.m4a")
print(call[10s:45s])
```

`transcribe` and `text` return a `Transcript`, which is aligned with source
time, so `find` on it gives durations you can slice with.

```monty
let call = audio("examples/call.m4a")
let words = call.text()
print(words.find("pricing"))
```

Video adds `frames`, which yields stills at an interval. Frames and slicing
need ffmpeg on the machine.

## The exact half

Everything on this page asks a model, so everything on this page is a
judgement. An image also has an extent, and every pixel in it has a colour,
and none of that is uncertain. [Pixels](/docs/pixels) is that half: `img.width`,
`img[x, y]`, `Colour`, and comparing two renders with a stated tolerance.
