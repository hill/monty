# A table holds one typed buffer per field, and arithmetic runs on whole
# columns.
# Run: monty run demos/science/planets.mt

type Planet = {
  mass: num,
  name: str,
  radius: num,
}

# Masses in 1e24 kg and mean radii in km, rounded.
let planets: Table[Planet] = Table([
  {mass: 0.33, name: "Mercury", radius: 2440},
  {mass: 4.87, name: "Venus", radius: 6052},
  {mass: 5.97, name: "Earth", radius: 6371},
  {mass: 0.642, name: "Mars", radius: 3390},
])

let G = 6.674e-11

## Surface gravity in metres per second squared, one per row.
fn gravity(t: Table[Planet]) -> Column[num] {
  let metres = t.radius * 1000
  return t.mass * 1e24 * G / (metres * metres)
}

fn main() {
  let g = gravity(planets)
  for i in range(len(planets)) {
    print("${planets[i].name}: ${round(g[i], 2)} m/s2")
  }
  let heavy = planets[planets.mass > 1]
  print("over 1e24 kg:", heavy.name.list())
}

test "earth is close to 9.8" {
  assert gravity(planets)[2] near 9.8 within 0.05
}

test "a mask keeps the rows it marks" {
  assert planets[planets.radius < 4000].name.list() == ["Mercury", "Mars"]
}
