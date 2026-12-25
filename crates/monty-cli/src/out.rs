//! Standard output, for a program whose reader may have gone away.

use std::io::{self, Write};

/// Writes to standard output. Rust ignores SIGPIPE, so a closed pipe arrives
/// as an error here, and leaves with the status a shell expects of it.
pub fn print(text: &str) {
    let mut out = io::stdout().lock();
    if let Err(e) = out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        if e.kind() == io::ErrorKind::BrokenPipe {
            std::process::exit(BROKEN_PIPE);
        }
    }
}

pub const BROKEN_PIPE: i32 = 141;

/// A line on standard output.
macro_rules! say {
    ($($arg:tt)*) => { $crate::out::print(&(format!($($arg)*) + "\n")) };
}
pub(crate) use say;

/// A line on standard error. Nothing is left to tell if that is closed.
macro_rules! complain {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}
pub(crate) use complain;

/// A failure of the operating system, without the error number.
pub fn reason(e: &io::Error) -> String {
    let text = e.to_string();
    text.split(" (os error").next().unwrap_or(&text).to_string()
}
