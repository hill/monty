//! Ctrl-C, and a reader of standard output that has gone away.
//!
//! A one-shot command dies where it stands. A REPL drops the entry it is
//! running and keeps its bindings, so there the signal only leaves a mark.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// What a shell expects of a process that an interrupt ended.
pub const STATUS: i32 = 130;

static KEEP: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);

/// The thread that reads and runs, which alone can be waiting on a read.
static WORKER: AtomicUsize = AtomicUsize::new(0);

extern "C" fn on_interrupt(signal: libc::c_int) {
    // The system hands a signal to any thread, and only the one that is
    // reading wakes for it.
    let worker = WORKER.load(Ordering::Relaxed);
    // Safety: both calls are allowed in a handler, and the worker outlives
    // every signal, since the process ends with it.
    unsafe {
        if worker != 0 && libc::pthread_self() as usize != worker {
            libc::pthread_kill(worker as libc::pthread_t, signal);
            return;
        }
    }
    // A second one before the first was noticed means nobody is looking.
    if !KEEP.load(Ordering::Relaxed) || PENDING.swap(true, Ordering::Relaxed) {
        monty_vm::abandon();
        // Safety: _exit is safe to call from a signal handler.
        unsafe { libc::_exit(STATUS) }
    }
    crate::engine::interrupt();
}

/// Ends the process when nobody can read what it prints. A socket or a child
/// that closed early raises the same signal, and there the write's own error
/// is the program's to deal with.
extern "C" fn on_closed_pipe(_: libc::c_int) {
    let mut out = libc::pollfd { fd: 1, events: libc::POLLOUT, revents: 0 };
    // Safety: poll and _exit are allowed in a handler, and poll writes only
    // to the struct above.
    unsafe {
        if libc::poll(&mut out, 1, 0) > 0 && out.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            monty_vm::abandon();
            libc::_exit(crate::out::BROKEN_PIPE);
        }
    }
}

pub fn install() {
    let handlers: [(_, extern "C" fn(libc::c_int)); 2] =
        [(libc::SIGINT, on_interrupt), (libc::SIGPIPE, on_closed_pipe)];
    for (signal, handler) in handlers {
        // Safety: each handler makes only calls a handler may. Without
        // SA_RESTART a read that is waiting for input returns, so a prompt
        // can be redrawn.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler as usize;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// Keeps a closed pipe's signal off the calling thread. The system may give it
/// to any thread, and only the one whose write failed gets it in time to
/// choose the exit status.
pub fn leave_pipes_to_others() {
    // Safety: changes this thread's mask from a set this frame owns.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGPIPE);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
}

/// From here on an interrupt leaves a mark for this thread instead of ending
/// the process.
pub fn keep_running() {
    // Safety: asks for this thread's own handle.
    WORKER.store(unsafe { libc::pthread_self() } as usize, Ordering::Relaxed);
    KEEP.store(true, Ordering::Relaxed);
}

/// Whether one came since the last look.
pub fn take() -> bool {
    PENDING.swap(false, Ordering::Relaxed)
}
