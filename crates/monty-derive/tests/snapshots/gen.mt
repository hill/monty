type Line = {sku: str where len(it) >= 3, count: num where it >= 1 and it == floor(it)}

@derive(Gen)
type Order = {
  id: num,
  lines: Line[] where len(it) >= 1,
  note: str?,
  paid: bool,
  status: "new" or "paid",
  took: dur where it < 3600s,
  total: num where it > 0,
}

@derive(Gen)
type Tree = {kids: Tree[], name: str where len(it) <= 3}

@derive(Gen)
type Die = num where it >= 1 and it <= 6 and it == floor(it)
