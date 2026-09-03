# Calling C from monty. Run: just run examples/ffi.mt
#
# A foreign block names a shared library and the functions monty wants
# from it. Nothing is imported to type-check this: the declaration is the
# only thing the checker reads, so `monty lint` never loads libc.

foreign "c" {
  fn strlen(cstr) -> i64
  fn abs(i32) -> i32
  fn atoi(cstr) -> i32
  fn getenv(cstr) -> cstr
}

# The C types are spelling for the marshalling. The monty-facing signature
# is ordinary monty: i32 and i64 are a num each way, and cstr is a str
# going in and a str? coming back, because a C string may be null.

print("strlen(\"monty\") =", strlen("monty"))
print("abs(-7) =", abs(0 - 7))
print("atoi(\"42\") + 1 =", atoi("42") + 1)

# A C string that comes back null is `missing`, so it pairs with ?? and
# with everything else monty does about absence.
print("HOME is set:", getenv("HOME") != missing)
print("NO_SUCH_VAR:", getenv("NO_SUCH_VAR") ?? "(unset)")

# strlen counts bytes; monty's len counts characters. They agree on ASCII
# and disagree on anything else, which is the classic FFI trap.
let ascii = "hello"
let japanese = "日本語"
print("ascii    bytes ${strlen(ascii)} chars ${len(ascii)}")
print("japanese bytes ${strlen(japanese)} chars ${len(japanese)}")

test "a C function is just a function" {
  assert strlen("") == 0
  assert strlen("monty") == 5
  assert abs(0 - 7) == 7
  assert abs(7) == 7
}

test "numbers cross the boundary intact" for {text, want} in [
  {text: "0", want: 0},
  {text: "42", want: 42},
  {text: "-7", want: 0 - 7},
  {text: "not a number", want: 0},
] {
  assert atoi(text) == want
}

test "a null char* comes back as missing" {
  assert getenv("MONTY_DEFINITELY_NOT_SET") == missing
  assert getenv("HOME") != missing
}

test "C counts bytes where monty counts characters" {
  # Both are right; they answer different questions. Passing len() where
  # C wants a byte count is how multi-byte text gets truncated.
  assert strlen("abc") == len("abc")
  assert strlen("日本語") == 9
  assert len("日本語") == 3
}
