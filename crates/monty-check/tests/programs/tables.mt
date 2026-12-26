# What a table does, written so any implementation of monty can run it.

type Body = {
  name: str,
  v: num,
  x: num,
}

fn bodies() -> Table[Body] {
  return Table([{name: "a", x: 0, v: 1}, {name: "b", x: 10, v: -2}, {name: "c", x: 4, v: 3}])
}

test "a table reads as rows" {
  let t = bodies()
  assert len(t) == 3
  assert t[1] == {name: "b", x: 10, v: -2}
  assert t[-1].name == "c"
  let names: str[] = []
  for r in t {
    names.push(r.name)
  }
  assert names == ["a", "b", "c"]
}

test "a field of a table is a column" {
  let t = bodies()
  assert t.x.list() == [0, 10, 4]
  assert t.x[1] == 10
  assert t.x[1:].list() == [10, 4]
  assert len(t.x) == 3
  assert 10 in t.x
}

test "rows and columns build the same table" {
  assert Table({name: ["a", "b", "c"], x: [0, 10, 4], v: [1, -2, 3]}) == bodies()
  assert Table(bodies().rows()) == bodies()
}

test "columns of different lengths make no table" {
  assert fails {
    Table({x: [1, 2], y: [1]})
  }
}

test "operators work a value at a time" {
  let t = bodies()
  assert (t.x + t.v * 2).list() == [2, 6, 10]
  assert (100 - t.x).list() == [100, 90, 96]
  assert (-t.x).list() == [0, -10, -4]
  assert (t.x > 3 and t.v > 0).list() == [false, false, true]
  assert (not t.x > 3).list() == [true, false, false]
  assert (t.name == "b").list() == [false, true, false]
  assert (Column([1s, 2s]) * 2).list() == [2s, 4s]
  assert abs(t.v).list() == [1, 2, 3]
}

test "columns add and lists join" {
  assert (Column([1, 2]) + Column([3, 4])).list() == [4, 6]
  assert [1, 2] + [3, 4] == [1, 2, 3, 4]
}

test "a bad pair of columns stops the program" {
  assert fails {
    Column([1, 2]) + Column([1])
  }
  assert fails {
    Column([1, 2]) / Column([1, 0])
  }
  assert fails {
    1 / Column([0])
  }
}

test "a mask keeps the rows where it is true" {
  let t = bodies()
  assert t[t.x > 3].name.list() == ["b", "c"]
  assert t.x[t.v > 0].list() == [0, 4]
  assert fails {
    t[Column([true])]
  }
}

test "a column of numbers picks rows by position" {
  let t = bodies()
  assert t[Column([2, 0, 2])].name.list() == ["c", "a", "c"]
  assert t.x[Column([-1])].list() == [4]
  assert fails {
    t[Column([3])]
  }
}

test "every write through the table lands" {
  let t = bodies()
  t[0].x = 7
  t.x[1] = 8
  t[2]["x"] = 9
  assert t.x.list() == [7, 8, 9]
  t[0] = {name: "z", x: 1, v: 1}
  assert t[0].name == "z"
  t.x = t.x * 2
  assert t.x.list() == [2, 16, 18]
  assert fails {
    t.x = Column([1])
  }
}

test "a column keeps its values when the table is written" {
  let t = bodies()
  let before = t.x
  t[0].x = 99
  t.push({name: "d", x: 5, v: 0})
  assert before.list() == [0, 10, 4]
  assert t.x.list() == [99, 10, 4, 5]
}

test "a row taken out is a copy" {
  let t = bodies()
  let r = t[0]
  r.x = 99
  assert t[0].x == 0
}

test "a table grows from empty" {
  let t: Table[Body] = Table()
  assert len(t) == 0
  assert t.x.sum() == 0
  t.push({name: "a", x: 1, v: 2, extra: true})
  t.push({name: "b", x: 3, v: 4})
  assert t.x.list() == [1, 3]
  assert fields(t) == ["name", "x", "v"]
}

test "a column can hold missing values" {
  type Reading = {
    at: num,
    value: num?,
  }
  let t: Table[Reading] = Table([{at: 0, value: 1}, {at: 1, value: 2}])
  t[1].value = missing
  t.push({at: 2, value: 3})
  assert t.value[0] == 1
  assert t.value[1] == missing
  assert t.value[2] == 3
  assert t[t.value != missing].at.list() == [0, 2]
}

test "with adds and replaces columns and leaves the first table alone" {
  let t = bodies()
  let u = t.with(x: t.x + t.v, fast: abs(t.v) > 1)
  assert u.x.list() == [1, 8, 7]
  assert u.fast.list() == [false, true, true]
  assert t.x.list() == [0, 10, 4]
}

test "the methods that make tables" {
  let t = bodies()
  assert t.filter(fn(r: Body) => r.x > 3).name.list() == ["b", "c"]
  assert t.sort(by: fn(r: Body) => r.x, desc: true).name.list() == ["b", "c", "a"]
  assert t.map(fn(r: Body) => r.x * r.v).list() == [0, -20, 12]
  assert t.take(2).name.list() == ["a", "b"]
  assert t.drop(2).name.list() == ["c"]
  assert t[1:].name.list() == ["b", "c"]
  assert t.chunk(2).map(fn(c: Table[Body]) => len(c)) == [2, 1]
  assert t.windows(2).map(fn(w: Table[Body]) => w.x.sum()) == [10, 14]
  let groups = t.group_by(fn(r: Body) => str(r.v > 0))
  assert groups["true"].name.list() == ["a", "c"]
}

test "the statistics of a column" {
  let c = Column([2, 4, 4, 4, 5, 5, 7, 9])
  assert c.sum() == 40
  assert c.mean() == 5
  assert c.sd() near 2.13809
  assert c.min() == 2
  assert c.max() == 9
  assert (c > 4).count() == 4
  assert (c > 1).all()
  assert not (c > 9).any()
  assert (c near c + 0.0000001).all()
}

test "an empty column has a sum and no mean" {
  let c = Column([1])[1:]
  assert c.sum() == 0
  assert c.min() == missing
  assert fails {
    c.mean()
  }
}

test "json arrives as rows or as columns" {
  type P = {
    x: num,
    y: num,
  }
  let rows = json_text("[{\"x\": 1, \"y\": 2}, {\"x\": 3, \"y\": 4}]") as Table[P]
  let columns = json_text("{\"x\": [1, 3], \"y\": [2, 4]}") as Table[P]
  assert rows == columns
  let good, bad = json_text("[{\"x\": 1, \"y\": 2}, {\"x\": \"no\", \"y\": 4}]") as Table[P]
  assert good.y.list() == [2]
  assert bad[0].path == "[1].x"
  assert json_of(rows).text() == "[{\"x\": 1, \"y\": 2}, {\"x\": 3, \"y\": 4}]"
}

test "a column packs again once its gaps are gone" {
  let c = Column([1, missing, 3])
  let seen = c[c != missing]
  assert seen.mean() == 2
  assert (seen * 2).list() == [2, 6]
  assert (seen == Column([1, 3])).all()
  assert c[2:].list() == [3]
}
