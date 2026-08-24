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
