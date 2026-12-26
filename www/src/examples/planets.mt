# A table holds one typed column per field, and arithmetic runs on whole
# columns. Masses in 1e24 kg and mean radii in km, rounded.
let planets = Table({
  name: ["Mercury", "Venus", "Earth", "Mars", "Jupiter", "Saturn"],
  mass: [0.33, 4.87, 5.97, 0.642, 1898, 568],
  radius: [2440, 6052, 6371, 3390, 69911, 58232],
})

let G = 6.674e-11
let metres = planets.radius * 1000
let gravity = planets.mass * 1e24 * G / (metres * metres)

# Which could you stand on without being much heavier than you are now?
let near_ours = planets[(gravity - 9.8).map(abs) < 7]
print(near_ours.name.list())

planets.with(gravity: gravity.map(fn(g: num) => round(g, 1)))
