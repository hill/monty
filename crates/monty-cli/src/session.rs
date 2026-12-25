//! `monty session`: one JSON object a line in, one a line out.
//!
//! `{"code": ..., "session": ..., "reset": ...}` asks, and
//! `{"ok": ..., "value": ..., "printed": ...}` answers. Bindings last as long
//! as their session does.

use crate::engine::{Engine, Stop};
use crate::interrupt;
use crate::out::reason;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::os::fd::FromRawFd;

pub fn serve() -> i32 {
    interrupt::keep_running();
    // A program or a child process that writes to standard output would
    // corrupt the protocol, so it keeps a copy of its own and everything
    // else aimed there lands on standard error.
    // Safety: the copy is a fresh descriptor that nothing else owns.
    let mut protocol = unsafe {
        let copy = libc::dup(1);
        if copy < 0 || libc::dup2(2, 1) < 0 {
            crate::out::complain!("error: {}", reason(&std::io::Error::last_os_error()));
            return 1;
        }
        std::fs::File::from_raw_fd(copy)
    };
    let mut sessions: HashMap<String, Engine> = HashMap::new();
    let mut input = std::io::stdin().lock();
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
    let engine = sessions.entry(name).or_insert_with(Engine::entry);
    let code = text(request.get("code"), "");
    let (result, printed) = engine.captured(|e| e.enter(&code));
    interrupt::take();
    match result {
        Ok(value) => json!({"ok": true, "value": value, "printed": printed}),
        Err(Stop::Error(message)) => failed(message, printed),
        // One interrupted probe must not cost every session its state.
        Err(Stop::Interrupted) => failed("interrupted".to_string(), printed),
    }
}
