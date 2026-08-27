# A match that leaves a case uncovered.

fn f(b: bool) -> num {
  return match b {
    true => 1
  }
}
print(f(true))
