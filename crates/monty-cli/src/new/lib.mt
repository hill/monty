## The same temperature in fahrenheit.
##
##     fahrenheit(100)  #=> 212
fn fahrenheit(degrees: num) -> num {
  return degrees * 9 / 5 + 32
}

## The mean of some temperatures, or missing when there are none.
##
##     average([10, 20])  #=> 15
##     average([])  #=> missing
fn average(readings: num[]) -> num? {
  if readings == [] {
    return missing
  }
  return readings.sum() / len(readings)
}

test "water freezes and boils" for {c, f} in [{c: 0, f: 32}, {c: 100, f: 212}] {
  assert fahrenheit(c) == f
}
