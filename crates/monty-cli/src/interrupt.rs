//! Ctrl-C.
//!
//! A one-shot command dies where it stands. A REPL drops the entry it is
//! running and keeps its bindings, so there the signal only leaves a mark.

use std::sync::atomic::{AtomicBool, Ordering};

/// What a shell expects of a process that an interrupt ended.
pub const STATUS: i32 = 130;

static KEEP: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);

extern "C" fn on_interrupt(_: libc::c_int) {
    // A second one before the first was noticed means nobody is looking.
    if !KEEP.load(Ordering::Relaxed) || PENDING.swap(true, Ordering::Relaxed) {
        // Safety: _exit is safe to call from a signal handler.
        unsafe { libc::_exit(STATUS) }
    }
    crate::engine::interrupt();
}

pub fn install() {
    // Safety: the handler touches only atomics and _exit. Without SA_RESTART
    // a read that is waiting for input returns, so a prompt can be redrawn.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_interrupt as extern "C" fn(libc::c_int) as usize;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }
}

/// From here on an interrupt leaves a mark instead of ending the process.
pub fn keep_running() {
    KEEP.store(true, Ordering::Relaxed);
}

/// Whether one came since the last look.
pub fn take() -> bool {
    PENDING.swap(false, Ordering::Relaxed)
}
