@derive(Csv)
type Sale = {
  sku: str,
  total: num where it >= 0,
  paid: bool = false,
  took: dur,
  note: str?,
  tags: str[],
}
