//! `monty session`: one JSON object a line in, one a line out.
//!
//! `{"code": ..., "session": ..., "reset": ...}` asks, and
//! `{"ok": ..., "value": ..., "printed": ...}` answers. Bindings last as long
//! as their session does. `"timeout"` is the seconds an entry may take.
//! `{"test": {"path": ..., "source": ..., "filter": ...}}` runs a file's tests
//! apart from every session.

use crate::engine::{Engine, Stop};
use crate::interrupt;
use crate::mcp::follow_owner;
use crate::out::reason;
use crate::test;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::time::Duration;

/// Takes standard input and output for a protocol of its own. A program or a
/// child process that wrote to the real one would corrupt the protocol, so
/// everything else aimed there lands on standard error. One that read the
/// real one would swallow a request, so it finds the end of its input.
pub fn private_pipes() -> std::io::Result<(File, File)> {
    let checked = |fd: i32| if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(fd) };
    let nothing = File::open("/dev/null")?;
    // Safety: each copy is a fresh descriptor that nothing else owns, and
    // no child inherits one.
    unsafe {
        let input = File::from_raw_fd(checked(libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3))?);
        let output = File::from_raw_fd(checked(libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 3))?);
        checked(libc::dup2(nothing.as_raw_fd(), 0))?;
        checked(libc::dup2(2, 1))?;
        Ok((input, output))
    }
}

pub fn serve() -> i32 {
    follow_owner();
    interrupt::keep_running();
    let (input, mut protocol) = match private_pipes() {
        Ok(pipes) => pipes,
        Err(e) => {
            crate::out::complain!("error: {}", reason(&e));
            return 1;
        }
    };
    let mut input = BufReader::new(input);
    let mut sessions: HashMap<String, Engine> = HashMap::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return 0,
            Ok(_) => {}
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        let reply = match serde_json::from_slice(&line) {
            Ok(request) => answer(&mut sessions, &request),
            Err(e) => failed(format!("malformed request: {e}"), String::new()),
        };
        // One write, so a reader never sees half a reply.
        if protocol.write_all((reply.to_string() + "\n").as_bytes()).is_err() {
            return crate::out::BROKEN_PIPE;
        }
    }
}

fn failed(error: String, printed: String) -> Value {
    json!({"ok": false, "error": error, "printed": printed})
}

/// A field as text. A caller that sends a number for a name means its digits.
fn text(value: Option<&Value>, otherwise: &str) -> String {
    match value {
        None => otherwise.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn answer(sessions: &mut HashMap<String, Engine>, request: &Value) -> Value {
    let Some(request) = request.as_object() else {
        return failed("a request is a JSON object".to_string(), String::new());
    };
    let name = text(request.get("session"), "default");
    let reset = request.get("reset");
    if reset.is_some_and(|r| !matches!(r, Value::Null | Value::Bool(false))) {
        sessions.remove(&name);
        return json!({"ok": true, "value": null, "printed": ""});
    }
    let limit = match request.get("timeout") {
        None | Some(Value::Null) => None,
        Some(t) => match t.as_f64().filter(|t| *t > 0.0).and_then(|t| Duration::try_from_secs_f64(t).ok()) {
            Some(limit) => Some(limit),
            None => return failed("timeout is a number of seconds above 0".to_string(), String::new()),
        },
    };
    if let Some(tests) = request.get("test").and_then(Value::as_object) {
        let field = |name: &str| tests.get(name).and_then(Value::as_str);
        return match test::outcome(field("path").unwrap_or("main.mt"), field("source"), field("filter"), limit) {
            Ok(outcome) => json!({"ok": true, "tests": outcome}),
            Err(why) => failed(why, String::new()),
        };
    }
    let engine = sessions.entry(name).or_insert_with(Engine::entry);
    let code = text(request.get("code"), "");
    engine.limit(limit);
    // One that came between two entries was for neither.
    interrupt::take();
    let (result, printed) = engine.captured(|e| e.enter(&code));
    interrupt::take();
    match result {
        Ok(value) => json!({"ok": true, "value": value, "printed": printed}),
        Err(Stop::Error(message)) => failed(message, printed),
        // One interrupted probe must not cost every session its state.
        Err(Stop::Interrupted) => failed("interrupted".to_string(), printed),
    }
}
