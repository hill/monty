type Boss = {
  name: str,
  tags: str[],
}
type P = {
  name: str,
  boss: Boss?,
  tags: str[],
}
let top: Boss = {name: "Ada", tags: ["x"]}
let r: P? = {name: "Bo", boss: top, tags: []}
let none: P? = missing
let side: num[m] = 3

fn boom() -> num {
  print("evaluated")
  return 1
}

test "power" {
  assert 2 ** 10 == 1024
  assert -2 ** 2 == -4
  assert 2 ** -1 == 0.5
  assert 2 ** 3 ** 2 == 512
  let area: num[m^2] = side ** 2
  assert area / side == side
  assert (Column([1, 2, 3]) ** 2).list() == [1, 4, 9]
  assert fails {
    let x = (0 - 1) ** 0.5
  }
  let x: num[m] = (side ** 2) ** 0.5
}

test "chains" {
  assert r?.name == "Bo"
  assert none?.boss?.name ?? "nobody" == "nobody"
  assert r?.boss?.name?.upper() == "ADA"
  assert none?.tags == missing
  assert none?.tags?.join("${boom()}") ?? "-" == "-"
  let f = fn(p: P?) => p?.boss?.name ?? "top"
  assert [r, none].map(f) == ["Ada", "top"]
}

test "a list streams" {
  fn total(s: Stream[num]) -> num {
    return s.collect().sum()
  }
  assert total([1, 2, 3].stream()) == 6
  assert ["a", "b"].stream().map(fn(s) => s.upper()).collect() == ["A", "B"]
}
