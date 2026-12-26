# Tables

`Table[T]` keeps rows of `T` by column. Build one from rows or from columns.

```monty
type Flight = {
  route: str,
  seats: num,
  sold: num,
}

let flights: Table[Flight] = Table([
  {route: "LHR-JFK", seats: 200, sold: 180},
  {route: "LHR-CDG", seats: 100, sold: 40},
  {route: "LHR-JFK", seats: 250, sold: 210},
])

test "columns build the same table" {
  let same = Table({route: ["LHR-JFK", "LHR-CDG", "LHR-JFK"], seats: [200, 100, 250], sold: [180, 40, 210]})
  assert same == flights
}
```

An index is a row and a field is a `Column`. Operators work on a whole column, so most loops are not needed.

```monty
test "a column is one value" {
  assert flights[1].route == "LHR-CDG"
  assert flights.sold.sum() == 430
  assert (flights.sold / flights.seats).list() == [0.9, 0.4, 0.84]
  assert (flights.sold > 100).count() == 2
}
```

`with` adds or replaces columns and gives a new table.

```monty
test "work out a column, then filter and sort" {
  let full = flights.with(load: flights.sold / flights.seats)
  let best = full.filter(fn(f) => f.load > 0.5).sort(by: fn(f) => f.load, desc: true)
  assert best.load.list() == [0.9, 0.84]
}
```

`group_by` gives a table for each key.

```monty
test "a total for each route" {
  let routes = flights.group_by(fn(f: Flight) => f.route)
  assert routes.keys() == ["LHR-JFK", "LHR-CDG"]
  assert routes["LHR-JFK"].sold.sum() == 390
}
```

Real data has gaps. A mask that asks for what is there takes the `?` off the type.

```monty
type Week = {
  week: num,
  co2: num?,
}

test "leave out the weeks with no reading" {
  let weeks: Table[Week] = Table([{week: 1, co2: 316.1}, {week: 2, co2: missing}, {week: 3, co2: 317.3}])
  let seen = weeks[weeks.co2 != missing]
  assert seen.co2.mean() near 316.7
}
```

`math` works on a whole column too, as in `math.log(t.mass)`. `Column` makes a column from a list and `list` turns it back. Slices of a column line up, which is how to take a difference.

```monty
test "differences between neighbours" {
  let height = Column([1, 4, 9, 16])
  assert (height[1:] - height[:-1]).list() == [3, 5, 7]
}
```
