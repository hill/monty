# What a unit does, written so any implementation of monty can run it. A
# unit is checked before the run and leaves no trace in the value.

test "arithmetic carries units" {
  let far: num[m] = 10
  let took: num[s] = 4
  let speed: num[m/s] = far / took
  assert speed == 2.5 as num[m/s]
  let there: num[m] = speed * took
  assert there == far
  let ratio: num = far / far
  assert ratio == 1
  let area: num[m^2] = far * far
  assert area == 100 as num[m^2]
  let hertz: num[1/s] = 1 / took
  assert hertz == 0.25 as num[1/s]
  assert -far < 0
}

test "a conversion is a rate" {
  let per: num[deg/rad] = 180 / 3.141592653589793
  let turn: num[rad] = 3.141592653589793
  let half: num[deg] = turn * per
  assert half near 180 as num[deg]
}

test "a unit goes on and comes off with as" {
  let raw = 3
  let x = raw as num[m]
  assert x as num == 3
  let c = Column([1, 2]) as Column[num[m]]
  assert (c as Column[num]).sum() == 3
}

test "columns carry units" {
  type Step = {t: num[s], x: num[m]}
  let t: Table[Step] = Table([{t: 0, x: 0}, {t: 2, x: 6}])
  let speed: Column[num[m/s]] = (t.x[1:] - t.x[:-1]) / (t.t[1:] - t.t[:-1])
  assert speed.list() == [3 as num[m/s]]
  let total: num[m] = t.x.sum()
  assert total == 6 as num[m]
  assert t.x.mean() == 3 as num[m]
  assert (t.x > 0).count() == 1
  t[0].x = 0
}

test "a function works in any unit" {
  fn middle[U](low: num[U], high: num[U]) -> num[U] {
    return low + (high - low) / 2
  }
  let x: num[m] = 4
  let there: num[m] = middle(0, x)
  assert there == 2 as num[m]
  assert middle(2, 4) == 3
}

test "json gets its units from the type" {
  type Arm = {reach: num[m] where it > 0, slack: num[m]?}
  let arm = json_text("{\"reach\": 1.5}") as Arm
  assert arm.reach == 1.5 as num[m]
  assert arm.slack ?? 0 == 0
  let bad = json_text("{\"reach\": -1}") as? Arm
  assert bad == missing
}
