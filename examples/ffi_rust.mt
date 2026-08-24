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
  fn montydemo_add(i32, i32) -> i32
  fn montydemo_fib(i32) -> i64
  fn montydemo_hypot(f64, f64) -> f64
  fn montydemo_word_count(cstr) -> i32
  fn montydemo_checksum(cstr) -> i64
}

print("add(2, 3)        =", montydemo_add(2, 3))
print("fib(50)          =", montydemo_fib(50))
print("hypot(3, 4)      =", montydemo_hypot(3, 4))
print("word_count       =", montydemo_word_count("the quick brown fox"))

# Rust owns the loop; monty owns the pipeline. Neither has to know how the
# other is implemented.
let fibs = [1, 5, 10, 20].map(montydemo_fib)
print("first few fibs   =", fibs)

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
