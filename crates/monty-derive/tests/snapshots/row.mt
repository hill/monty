type Status = "new" or "paid"

@derive(Row)
type Order = {
  id: num,
  sku: str where len(it) >= 3,
  total: num where it >= 0,
  status: Status = "new",
  gift: bool = false,
  tags: str[],
  note: str?,
  extra: Json,
}

@derive(Row(table: "order", key: "code"))
type Entry = {code: str, group: num}

@derive(Row)
type Reading = {at: num, value: num}
