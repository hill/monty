//! `web` is monty nearly all the way down to its sockets. What is here is the
//! part of its small server that has to give up on a visitor, which a program
//! reading from a socket has no way to do.

use monty_vm::native::{Host, Package};
use monty_vm::{Cut, Result, Socket, Value, Wire};
use std::time::{Duration, Instant};

pub static PACKAGE: Package = Package {
    name: "web",
    source: include_str!("../packages/web.mt"),
    through: &[],
    natives: &[("_head", head), ("_body", body), ("_answer", answer)],
};

/// How long a visitor has for each part, however steadily it trickles.
const PATIENCE: Duration = Duration::from_secs(10);
const HEAD_LIMIT: usize = 32 * 1024;

/// Works on a visitor's connection. Missing when the visitor hung up or was
/// too slow, since neither is a fault of the program.
fn with(peer: &Value, work: impl FnOnce(&mut Wire, Instant) -> std::result::Result<Value, Cut>) -> Result<Value> {
    let socket = peer.downcast::<Socket>()?;
    let mut wire = socket.take();
    let done = work(&mut wire, Instant::now() + PATIENCE);
    socket.put(wire);
    match done {
        Ok(v) => Ok(v),
        Err(Cut::Stopped(e)) => Err(e),
        Err(Cut::Late | Cut::Closed | Cut::Lost(_)) => Ok(Value::Missing),
    }
}

fn text(bytes: &[u8]) -> Value {
    Value::str(String::from_utf8_lossy(bytes).into_owned())
}

/// The request line and the headers, up to the blank line.
fn head(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    with(&args[0], |wire, until| {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") && !head.ends_with(b"\n\n") {
            if head.len() >= HEAD_LIMIT {
                return Ok(Value::Missing);
            }
            head.extend(wire.take_by(1, until)?);
        }
        Ok(text(&head))
    })
}

fn body(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let size = args[1].as_count("the body's length")?;
    with(&args[0], |wire, until| Ok(text(&wire.take_by(size, until)?)))
}

fn answer(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let words = args[1].as_str()?.to_string();
    with(&args[0], |wire, until| {
        let sent = wire.send_by(words.as_bytes(), until);
        wire.close();
        sent.map(|()| Value::Nil)
    })?;
    Ok(Value::Nil)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::tests::TestHost;
    use std::io::Write;
    use std::net::TcpListener;

    /// What each native makes of a visitor who sends `bytes` and hangs up.
    fn visited(bytes: &[u8], size: f64) -> (Option<String>, Option<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let wire = Wire::open("127.0.0.1", port, false, Instant::now() + PATIENCE).unwrap();
        let (mut far, _) = listener.accept().unwrap();
        far.write_all(bytes).unwrap();
        drop(far);
        let (peer, host) = (Socket::new(wire), &mut TestHost::new());
        let head = head(host, &[peer.clone()]).unwrap();
        let body = body(host, &[peer.clone(), Value::Num(size)]).unwrap();
        for _ in 0..3 {
            answer(host, &[peer.clone(), Value::str("HTTP/1.1 200 OK\r\n\r\n")]).unwrap();
        }
        let said = |v: Value| v.as_str().ok().map(String::from);
        (said(head), said(body))
    }

    #[test]
    fn a_visitor_who_leaves_early_is_missing_and_not_a_failure() {
        let whole = "POST / HTTP/1.1\r\nhost: here\r\n\r\n";
        let is = |text: &str| Some(text.to_string());
        assert_eq!(visited(format!("{whole}abc").as_bytes(), 3.0), (is(whole), is("abc")));
        assert_eq!(visited(format!("{whole}ab").as_bytes(), 3.0), (is(whole), None));
        assert_eq!(visited(b"POST / HT", 0.0).0, None);
        assert_eq!(visited(&vec![b'x'; HEAD_LIMIT + 1], 0.0).0, None);
        assert_eq!(visited(b"", 1.0), (None, None));
    }
}
