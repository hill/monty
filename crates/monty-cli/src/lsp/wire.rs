//! Messages as they cross the pipe. Each is a header block and then a body
//! of JSON whose length the header gives.

use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
pub const NOT_INITIALIZED: i64 = -32002;
pub const REQUEST_FAILED: i64 = -32803;

pub enum Incoming {
    Message(Value),
    /// A body that is not JSON.
    Garbled(String),
}

/// The next message, or None at the end. A block with no usable length is
/// passed over, since the next header is where the stream makes sense again.
pub fn read(input: &mut impl BufRead) -> io::Result<Option<Incoming>> {
    loop {
        let mut length = None;
        loop {
            let mut line = Vec::new();
            if input.read_until(b'\n', &mut line)? == 0 {
                return Ok(None);
            }
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.trim().eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse::<u64>().ok();
                }
            }
        }
        let Some(length) = length else { continue };
        // The body grows as it arrives, so a length that lies costs nothing.
        let mut body = Vec::new();
        if input.take(length).read_to_end(&mut body)? < length as usize {
            return Ok(None);
        }
        return Ok(Some(match serde_json::from_slice(&body) {
            Ok(message) => Incoming::Message(message),
            Err(e) => Incoming::Garbled(e.to_string()),
        }));
    }
}

fn send(message: Value) {
    let body = message.to_string();
    let mut out = io::stdout().lock();
    // An editor that has gone closes the other pipe as well, and that is
    // what ends the server.
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| out.flush());
}

pub fn answer(id: Value, result: Result<Value, (i64, String)>) {
    send(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    });
}

pub fn notify(method: &str, params: Value) {
    send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
}
