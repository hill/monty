use "sys"

@derive(Csv, Gen)
type Sale = {
  sku: str,
  total: num where it >= 0,
  paid: bool = false,
  took: dur,
  note: str?,
  tags: str[],
}

test "sales survive a file" {
  let path = "${sys.env("TMPDIR") ?? "/tmp"}/monty-derive-sales.csv"
  let sales = range(100).map(fn(_: num) => Sale.draw())
  assert Sale.write_csv(path, sales) == 100
  let back = Sale.read_csv(path)
  assert json_of(back).text() == json_of(sales).text()
  assert len(Sale.stream_csv(path).take(3).collect()) == 3
}

test "a cell that does not fit is refused" {
  let path = "${sys.env("TMPDIR") ?? "/tmp"}/monty-derive-bad.csv"
  sys.write(path, "sku,total,took,tags\na,-1,1,[]\n")
  assert fails {
    Sale.read_csv(path)
  }
}
