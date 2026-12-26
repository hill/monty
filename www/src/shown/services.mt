service Thermometer {
  fn celsius() -> num
}

layer Fixed(degrees: num): Thermometer {
  fn celsius() -> num => degrees
}

fn freezing() -> bool => Thermometer.celsius() <= 0

test "it freezes below zero" {
  provide Fixed(-4) {
    assert freezing()
  }
}
