type P = {
  name: str,
  boss: P?,
}
type Tree = {
  value: num,
  kids: Tree[],
}
type Dir = {
  name: str,
  entries: Map[str, Node],
}
type Node = {
  file: str?,
  dir: Dir?,
}
type Gen[T] = {
  value: T,
  next: Gen[T]?,
}
type J = (num, J[])
type Kids = Fam[]
type Fam = {
  n: num,
  kids: Kids,
}
type Org = {
  name: str,
  teams: Table[Org],
}
type Bin = {
  left: Bin?,
  v: num where it > 0,
  right: Bin?,
  w: num[m]?,
}

fn total(t: Tree) -> num => t.value + t.kids.map(total).sum()
fn depth(p: P) -> num {
  if p.boss == missing {
    return 1
  }
  return 1 + depth(p.boss)
}
fn size[T](g: Gen[T]) -> num => match g.next {
  missing => 1
  n       => 1 + size(n)
}
fn insert(b: Bin?, v: num) -> Bin {
  if b == missing {
    return {left: missing, v: v as num where it > 0, right: missing, w: missing}
  }
  if v < b.v {
    return {...b, left: insert(b.left, v)}
  }
  return {...b, right: insert(b.right, v)}
}

test "a type may hold itself" {
  let top: P = {name: "Ada", boss: missing}
  let r: P = {name: "Bo", boss: top}
  let s: P = {name: "Cy", boss: r}
  assert depth(s) == 3
  assert s.boss?.boss?.name == "Ada"
  assert s == {name: "Cy", boss: r}
  assert s != r
  let t: Tree = {value: 1, kids: [{value: 2, kids: []}, {value: 3, kids: [{value: 4, kids: []}]}]}
  assert total(t) == 10
  t.kids.push({value: 5, kids: []})
  assert total(t) == 15
  let j = json_text("{\"value\": 1, \"kids\": [{\"value\": 2, \"kids\": []}]}")
  let u: Tree = j
  assert total(u) == 3
  assert total(j as Tree) == 3
  let bad, issues = json_text("{\"value\": 1, \"kids\": [{\"value\": \"x\", \"kids\": []}]}") as Tree
  assert issues[0].path == "kids[0].value"
  let g: Gen[str] = {value: "a", next: {value: "b", next: missing}}
  assert size(g) == 2
  let d: Dir = {name: "/", entries: Map()}
  d.entries["a"] = {file: missing, dir: {name: "a", entries: Map()}}
  assert len(d.entries) == 1
  let f: Fam = {n: 1, kids: [{n: 2, kids: []}]}
  assert f.kids[0].n == 2
  let o: Org = {name: "x", teams: Table([{name: "y", teams: Table([])}])}
  assert o.teams[0].name == "y"
  let b = insert(insert(insert(missing, 5), 3), 9)
  assert b.left?.v == 3
  let x: J = (1, [(2, [])])
  let (n, more) = x
  assert n == 1 and len(more) == 1
}

type Ring = {
  name: str,
  kids: Ring[],
}

test "a value may hold itself" {
  let a: Ring = {name: "a", kids: []}
  a.kids.push(a)
  let b: Ring = {name: "a", kids: []}
  b.kids.push(b)
  assert a == b
  assert str(a) == "{name: \"a\", kids: [...]}"
  assert a as? Ring == missing
  assert fails {
    json_of(a)
  }
}
