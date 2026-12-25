# Units

A unit goes in the type of a number. The checker follows it through arithmetic, and the running program holds a plain number. Any name works as a unit.

```monty
fn speed(distance: num[m], time: num[s]) -> num[m/s] {
  return distance / time
}

test "units multiply and cancel" {
  let far: num[m] = 100
  let took: num[s] = 20
  let pace: num[m/s] = speed(far, took)
  assert pace as num == 5
  let back: num[m] = pace * took
  assert back == far
  let ratio: num = far / back
  assert ratio == 1
}
```

Swapping the arguments of `speed` is refused before anything runs. So is adding metres to seconds.

A literal takes the unit that is wanted. `as` puts a unit on a number that has none, or takes it off.

```monty
test "in and out of units" {
  let reading = num("12.5")
  let depth = reading as num[m]
  assert depth as num == 12.5
}
```

A conversion is a rate, so the checker sees whether it was applied the right way up.

```monty
let feet_per_metre: num[ft/m] = 3.28084

test "a conversion" {
  let height: num[m] = 100
  let imperial: num[ft] = height * feet_per_metre
  assert imperial as num near 328.084
}
```

A type parameter in the unit makes a function work for any of them. Columns and record fields carry units too.

```monty
type Step = {
  at: num[s],
  x: num[m],
}

fn midpoint[U](low: num[U], high: num[U]) -> num[U] {
  return low + (high - low) / 2
}

test "a column has a unit" {
  let track: Table[Step] = Table([{at: 0, x: 0}, {at: 2, x: 6}])
  let total: num[m] = track.x.sum()
  assert midpoint(0, total) as num == 3
}
```
