# Maps and sets: building, reading, membership, iteration and removal.

let counts = Map()
for w in "the cat the hat the mat".words() {
  counts[w] = (counts.get(w) ?? 0) + 1
}
print(counts)
print(counts.keys(), counts.values(), len(counts))
print(counts["the"], counts.get("dog"), counts.get("dog") ?? 0)
print("cat" in counts, "dog" in counts, counts.has("hat"))
print(counts.keys().max_by(fn(k: str) => counts[k]))

for word in counts {
  print("word", word, counts[word])
}

print(counts.remove("cat"), counts.remove("cat"))
print(counts)

let empty: Map[str, num] = Map()
print(empty, len(empty), empty.keys(), empty.get("a"))

let durations: Map[dur, str] = Map()
durations[30s] = "half"
durations[60s] = "whole"
print(durations, durations[60s])

let seen = Set()
print([3, 1, 3, 2, 1].filter(fn(n: num) => seen.add(n)))
print(seen, len(seen), seen.items())
print(2 in seen, 9 in seen, seen.has(3))
print(seen.remove(3), seen.remove(3), seen)

let letters = Set(["b", "a", "b"])
print(letters, letters.items())
for letter in letters {
  print("letter", letter)
}

let none: Set[num] = Set()
print(none, len(none), none.items(), 1 in none)
