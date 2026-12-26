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

`join` pairs the rows that share a key. `left_join` keeps rows with no match and leaves their new columns `missing`.

```monty
test "a fact from another table" {
  let airports = Table({route: ["LHR-JFK"], miles: [3451]})
  assert flights.join(airports, on: "route").miles.list() == [3451, 3451]
  assert flights.left_join(airports, on: "route").miles.list() == [3451, missing, 3451]
}
```

`math` works on a whole column too, as in `math.log(t.mass)`. `Column` makes a column from a list and `list` turns it back. Slices of a column line up, which is how to take a difference.

```monty
test "differences between neighbours" {
  let height = Column([1, 4, 9, 16])
  assert (height[1:] - height[:-1]).list() == [3, 5, 7]
}
```

`csv.typed` reads a file into a table, with the kind of each column that is not text. A `?` lets a cell be empty. Nothing skips a gap by itself, so `compact` says where one is left out.

```monty
use "csv"
type Plot = {
  site: str,
  ph: num?,
}

test "a file with a gap" {
  provide MemFs({"soil.csv": "site,ph\nnorth,6.8\nsouth,\neast,5.9\n"}) {
    let soil = csv.typed("soil.csv", {ph: "num?"}) as Table[Plot]
    assert len(soil) == 3
    assert mean(soil.ph.list().compact()) near 6.35
  }
}
```
