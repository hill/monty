//! A tiny Rust library for monty to call, to show that a `foreign` block
//! reaches anything with a C ABI, not just C.
//!
//! Rust exposes one through `extern "C"` and `#[no_mangle]`, which is the
//! same interface libc presents, so monty needs nothing new to call it.

use std::ffi::{c_char, c_double, c_int, c_longlong, CStr};

#[no_mangle]
pub extern "C" fn montydemo_add(a: c_int, b: c_int) -> c_int {
    a.wrapping_add(b)
}

/// The nth Fibonacci number, computed iteratively.
#[no_mangle]
pub extern "C" fn montydemo_fib(n: c_int) -> c_longlong {
    let (mut a, mut b) = (0i64, 1i64);
    for _ in 0..n.max(0) {
        let next = a.wrapping_add(b);
        a = b;
        b = next;
    }
    a
}

#[no_mangle]
pub extern "C" fn montydemo_hypot(x: c_double, y: c_double) -> c_double {
    x.hypot(y)
}

/// How many whitespace-separated words a string holds. Borrowed for the
/// call only, so there is nothing for either side to free.
///
/// # Safety
/// `text` must be a valid NUL-terminated C string, or null.
#[no_mangle]
pub unsafe extern "C" fn montydemo_word_count(text: *const c_char) -> c_int {
    if text.is_null() {
        return 0;
    }
    match unsafe { CStr::from_ptr(text) }.to_str() {
        Ok(s) => s.split_whitespace().count() as c_int,
        Err(_) => -1,
    }
}

/// A stable checksum, so monty can prove the bytes crossed intact. Counts
/// bytes, not characters, which is the trap when passing text to C.
///
/// # Safety
/// `text` must be a valid NUL-terminated C string, or null.
#[no_mangle]
pub unsafe extern "C" fn montydemo_checksum(text: *const c_char) -> c_longlong {
    if text.is_null() {
        return 0;
    }
    unsafe { CStr::from_ptr(text) }
        .to_bytes()
        .iter()
        .fold(0i64, |acc, b| acc.wrapping_mul(31).wrapping_add(*b as i64))
}

// ---- structs by value ----------------------------------------------
//
// `#[repr(C)]` is what makes the layout something other languages can
// agree on; `repr(Rust)` is deliberately unspecified.

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub x: c_double,
    pub y: c_double,
}

#[no_mangle]
pub extern "C" fn montydemo_distance(a: Point, b: Point) -> c_double {
    (a.x - b.x).hypot(a.y - b.y)
}

#[no_mangle]
pub extern "C" fn montydemo_midpoint(a: Point, b: Point) -> Point {
    Point {
        x: (a.x + b.x) / 2.0,
        y: (a.y + b.y) / 2.0,
    }
}

// ---- callbacks -----------------------------------------------------
//
// Rust owns the loop and calls back into monty. The callback is an
// `extern "C" fn`, so it is an ordinary function pointer.

/// Apply `f` to `start`, `times` over.
#[no_mangle]
pub extern "C" fn montydemo_repeat(
    f: extern "C" fn(c_int) -> c_int,
    times: c_int,
    start: c_int,
) -> c_int {
    let mut value = start;
    for _ in 0..times.max(0) {
        value = f(value);
    }
    value
}

/// Sum `f(0) + f(1) + ... + f(n-1)`, so the callback is hit many times.
#[no_mangle]
pub extern "C" fn montydemo_sum_map(f: extern "C" fn(c_int) -> c_longlong, n: c_int) -> c_longlong {
    (0..n.max(0)).fold(0i64, |acc, i| acc.wrapping_add(f(i)))
}

/// Keep the elements `wanted` accepts, and report how many there were.
/// Shows a callback deciding control flow inside Rust.
#[no_mangle]
pub extern "C" fn montydemo_count_where(
    wanted: extern "C" fn(c_int) -> c_int,
    from: c_int,
    to: c_int,
) -> c_int {
    (from..to).filter(|i| wanted(*i) != 0).count() as c_int
}
