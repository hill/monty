# Media are values. Under MONTY_FAKE the providers are deterministic
# stand-ins, so what this pins is the language surface and the
# presentation, not any model's judgement.

let photo = image("examples/bus.jpg")
let note = image("examples/note.png")
let call = audio("examples/call.m4a")
let street = video("examples/street.mp4")

print(photo)
print(call)
print(street)

print(note.text())
print(call.text())

print(note ~ "a roadmap planning note")
print(note ~ "a photo of a dog")

let people = photo.find("person")
print(people)
print(len(people), len(people @ 0.5), len(people @ 0.99))

let crowd = photo.count("person")
print(mean(crowd))
if (crowd >= 0) @ 0.8 {
  print("at least none, surely")
}

print("bus" in photo)
print("next steps" in call)

# A region is an image, so it slices and prints like one. Nothing here
# runs a model over it, because a crop reaches a provider as a temporary
# file and the fake ones key off the file name.
let closest = photo[people[0]]
print(closest)

print(call.find("budget"))
print(call[1s:3s])

for c in street.find("bus") {
  print(c)
}
