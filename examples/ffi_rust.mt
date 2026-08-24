# Calling Rust from monty.
#
# Build it first: just rust-demo
# Then run:       just run examples/ffi_rust.mt
#
# A foreign block reaches anything that exposes a C ABI, and Rust exposes
# one through `extern "C"` and `#[no_mangle]`. So there is nothing here
# that a C library would not also need: the ABI is the interface, not the
# language on the other side. The source is in examples/rust/src/lib.rs.
#
# The library is named by a path rather than a plain name, so it resolves
# against this file rather than against whatever the linker knows about.

foreign "./rust/target/release/libmontydemo.so" {
  struct Point {x: f64, y: f64}
  fn montydemo_add(a: i32, b: i32) -> i32
  fn montydemo_fib(n: i32) -> i64
  fn montydemo_hypot(x: f64, y: f64) -> f64
  fn montydemo_word_count(text: cstr) -> i32
  fn montydemo_checksum(text: cstr) -> i64
  fn montydemo_distance(a: Point, b: Point) -> f64
  fn montydemo_midpoint(a: Point, b: Point) -> Point
  fn montydemo_repeat(f: fn(i32) -> i32, times: i32, start: i32) -> i32
  fn montydemo_sum_map(f: fn(i32) -> i64, n: i32) -> i64
  fn montydemo_count_where(wanted: fn(i32) -> i32, from: i32, to: i32) -> i32
}
# A C struct passed and returned by value. Monty sees a record.

# A callback: Rust owns the loop and calls back into monty.

# Parameters are named, so a call site may say which is which.
print("add(2, 3)        =", montydemo_add(2, 3))
print("add named        =", montydemo_add(a: 2, b: 3))
print("fib(50)          =", montydemo_fib(50))
print("hypot(3, 4)      =", montydemo_hypot(3, 4))
print("word_count       =", montydemo_word_count("the quick brown fox"))

# Rust owns the loop; monty owns the pipeline. Neither has to know how the
# other is implemented.
let fibs = [1, 5, 10, 20].map(montydemo_fib)
print("first few fibs   =", fibs)

# A struct crosses by value, in and out, as an ordinary record.
let a = {x: 0, y: 0}
let b = {x: 3, y: 4}
print("distance         =", montydemo_distance(a, b))
print("midpoint         =", montydemo_midpoint(a, b))

# And a monty function crosses the other way, for Rust to call.
print("repeat double    =", montydemo_repeat(fn(n: num) -> num { return n * 2 }, 5, 1))
print("sum of squares   =", montydemo_sum_map(fn(n: num) -> num { return n * n }, 5))
print("evens in 0..20   =", montydemo_count_where(fn(n: num) -> num { if n % 2 == 0 { return 1 } return 0 }, 0, 20))

test "integers cross intact" for {a, b, want} in [
  {a: 0, b: 0, want: 0},
  {a: 2, b: 3, want: 5},
  {a: 0 - 7, b: 7, want: 0},
] {
  assert montydemo_add(a, b) == want
}

test "an i64 result larger than an i32 comes back whole" {
  # fib(50) is 12586269025, well past what an i32 could carry.
  assert montydemo_fib(50) == 12586269025
  assert montydemo_fib(0) == 0
  assert montydemo_fib(1) == 1
}

test "floats keep their precision" {
  assert montydemo_hypot(3, 4) == 5
  assert montydemo_hypot(0, 0) == 0
}

test "strings arrive as Rust sees them" for {text, words} in [
  {text: "", words: 0},
  {text: "one", words: 1},
  {text: "the quick brown fox", words: 4},
  {text: "  padded   out  ", words: 2},
] {
  assert montydemo_word_count(text) == words
}

test "the bytes cross unchanged, including multi-byte text" {
  # Rust checksums bytes, so this also pins down the UTF-8 encoding monty
  # hands over: the same string must produce the same number every time.
  assert montydemo_checksum("") == 0
  assert montydemo_checksum("a") == 97
  assert montydemo_checksum("abc") == 96354
  # Three characters, nine bytes, and Rust sees all nine.
  assert len("日本語") == 3
  assert montydemo_checksum("日本語") != montydemo_checksum("日本")
}

test "a foreign function is an ordinary value" {
  # It can be passed to map like anything else.
  assert [1, 2, 3].map(montydemo_fib) == [1, 1, 2]
}

# ---- structs -------------------------------------------------------

test "a struct crosses by value in both directions" for {ax, ay, bx, by, want} in [
  {ax: 0, ay: 0, bx: 3, by: 4, want: 5},
  {ax: 1, ay: 1, bx: 1, by: 1, want: 0},
  {ax: 0 - 3, ay: 0, bx: 0, by: 4, want: 5},
] {
  assert montydemo_distance({x: ax, y: ay}, {x: bx, y: by}) == want
}

test "a struct comes back as an ordinary record" {
  let mid = montydemo_midpoint({x: 0, y: 0}, {x: 3, y: 5})
  assert mid.x == 1.5
  assert mid.y == 2.5
}

# ---- callbacks -----------------------------------------------------

test "rust calls back into monty" for {times, want} in [
  {times: 0, want: 1},
  {times: 1, want: 2},
  {times: 5, want: 32},
] {
  assert montydemo_repeat(fn(n: num) -> num { return n * 2 }, times, 1) == want
}

test "a callback is hit once per element" {
  # 0 + 1 + 4 + 9 + 16
  assert montydemo_sum_map(fn(n: num) -> num { return n * n }, 5) == 30
}

test "a callback decides control flow inside rust" {
  assert montydemo_count_where(fn(n: num) -> num { if n % 2 == 0 { return 1 } return 0 }, 0, 20) == 10
}

test "a callback closes over its surroundings" {
  let factor = 3
  assert montydemo_repeat(fn(n: num) -> num { return n * factor }, 2, 1) == 9
}

test "a callback that fails stops the program at the call site" {
  # It cannot be thrown through a Rust stack frame, so the failure is
  # held, C is given a defined value, and it is raised the moment the
  # foreign call returns. Loud, never silent, never undefined.
  assert fails {
    montydemo_repeat(fn(n: num) -> num { fail("the callback gave up") return n }, 3, 1)
  }
}

test "the program is still usable after a callback failed" {
  assert fails {
    montydemo_repeat(fn(n: num) -> num { fail("boom") return n }, 3, 1)
  }
  # No pending failure leaks into the next call.
  assert montydemo_repeat(fn(n: num) -> num { return n + 1 }, 3, 0) == 3
}

test "named arguments say which parameter is which" {
  assert montydemo_add(a: 2, b: 3) == 5
  assert montydemo_add(2, b: 3) == 5
  assert montydemo_hypot(x: 3, y: 4) == 5
}
