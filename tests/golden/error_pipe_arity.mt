# The pipe fills the first slot, so the count the author wrote and the
# count reported differ by one. The message says which is which.

fn two(a: num, b: num) -> num {
  return a + b
}
print(1 |> two(2, 3))
