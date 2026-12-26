//! HTTP/1.1 on the wire: requests read under limits, and responses written.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const HEAD_LIMIT: usize = 32 * 1024;
const HEADER_LIMIT: usize = 100;
const HEAD_TIME: Duration = Duration::from_secs(15);
const BODY_TIME: Duration = Duration::from_secs(120);

pub type Pairs = Vec<(String, String)>;

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    /// As it was sent, so `%2F` inside a segment never splits it.
    pub path: String,
    pub query: Pairs,
    /// Names in lower case.
    pub headers: Pairs,
    pub body: String,
    pub keep_alive: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Why a request got no further than the wire.
#[derive(Debug)]
pub enum Refusal {
    /// The other side left, or never said anything.
    Gone,
    Status(u16, &'static str),
}

impl From<io::Error> for Refusal {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Refusal::Status(408, "the request took too long"),
            _ => Refusal::Gone,
        }
    }
}

type Read1<T> = Result<T, Refusal>;

fn bad<T>(why: &'static str) -> Read1<T> {
    Err(Refusal::Status(400, why))
}

/// One connection, and whatever arrived on it beyond the last request.
pub struct Peer {
    pub stream: Arc<TcpStream>,
    held: Vec<u8>,
}

impl Peer {
    pub fn new(stream: Arc<TcpStream>) -> Self {
        Peer { stream, held: Vec::new() }
    }

    /// Waits for the first byte of a request, giving up early when `stop`
    /// says so. A connection between requests costs nothing to drop.
    pub fn wait(&mut self, idle: Duration, stop: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + idle;
        while self.held.is_empty() {
            if stop() || Instant::now() >= deadline {
                return false;
            }
            match self.fill(Instant::now() + Duration::from_millis(250)) {
                Ok(()) | Err(Refusal::Status(..)) => {}
                Err(Refusal::Gone) => return false,
            }
        }
        true
    }

    /// Reads whatever comes next, at least one byte of it.
    fn fill(&mut self, deadline: Instant) -> Read1<()> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut).into());
        }
        self.stream.set_read_timeout(Some(left)).map_err(Refusal::from)?;
        let mut chunk = [0u8; 16 * 1024];
        match (&*self.stream).read(&mut chunk) {
            Ok(0) => Err(Refusal::Gone),
            Ok(n) => {
                self.held.extend_from_slice(&chunk[..n]);
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn take(&mut self, n: usize, deadline: Instant) -> Read1<Vec<u8>> {
        while self.held.len() < n {
            self.fill(deadline)?;
        }
        let rest = self.held.split_off(n);
        Ok(std::mem::replace(&mut self.held, rest))
    }

    /// A line of chunked framing, without its ending.
    fn line(&mut self, deadline: Instant) -> Read1<String> {
        loop {
            if let Some(end) = self.held.windows(2).position(|w| w == b"\r\n") {
                let line = self.take(end + 2, deadline)?;
                // Some readers end a line at either byte alone.
                if line[..end].iter().any(|b| matches!(b, b'\r' | b'\n')) {
                    return bad("the chunked body is malformed");
                }
                return String::from_utf8(line[..end].to_vec()).or_else(|_| bad("the chunked body is malformed"));
            }
            if self.held.len() > 4096 {
                return bad("the chunked body is malformed");
            }
            self.fill(deadline)?;
        }
    }

    pub fn request(&mut self, body_limit: usize) -> Read1<Request> {
        let deadline = Instant::now() + HEAD_TIME;
        let mut looked: usize = 0;
        loop {
            // Parsed once it is whole, so that a head sent a byte at a time
            // costs no more than any other.
            if self.held[looked.saturating_sub(3)..].windows(4).any(|w| w == b"\r\n\r\n") {
                if let Some((request, used, framing)) = parse_head(&self.held)? {
                    self.held.drain(..used);
                    return self.body(request, framing, body_limit);
                }
            }
            looked = self.held.len();
            if self.held.len() >= HEAD_LIMIT {
                return Err(Refusal::Status(431, "the request headers are too large"));
            }
            self.fill(deadline)?;
        }
    }

    fn body(&mut self, mut request: Request, framing: Framing, limit: usize) -> Read1<Request> {
        const LARGE: Refusal = Refusal::Status(413, "the request body is too large");
        if matches!(framing, Framing::Length(n) if n > limit) {
            return Err(LARGE);
        }
        let waits = request.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue"));
        if waits && !matches!(framing, Framing::Length(0)) {
            (&*self.stream).write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(Refusal::from)?;
        }
        let deadline = Instant::now() + BODY_TIME;
        let bytes = match framing {
            Framing::Length(n) => self.take(n, deadline)?,
            Framing::Chunked => {
                let mut out = Vec::new();
                loop {
                    let line = self.line(deadline)?;
                    let digits = line.split(';').next().unwrap_or_default();
                    let hex = !digits.is_empty() && digits.len() <= 8 && digits.bytes().all(|b| b.is_ascii_hexdigit());
                    let size = hex.then(|| usize::from_str_radix(digits, 16).ok()).flatten();
                    let Some(size) = size else { return bad("the chunked body is malformed") };
                    if size == 0 {
                        break;
                    }
                    if out.len() + size > limit {
                        return Err(LARGE);
                    }
                    out.extend(self.take(size, deadline)?);
                    if self.take(2, deadline)? != b"\r\n" {
                        return bad("the chunked body is malformed");
                    }
                }
                let mut trailers = 0;
                while !self.line(deadline)?.is_empty() {
                    trailers += 1;
                    if trailers > HEADER_LIMIT {
                        return bad("the chunked body is malformed");
                    }
                }
                out
            }
        };
        request.body =
            String::from_utf8(bytes).map_err(|_| Refusal::Status(415, "the request body is not UTF-8 text"))?;
        Ok(request)
    }
}

#[derive(Debug, Clone, Copy)]
enum Framing {
    Length(usize),
    Chunked,
}

/// None until the whole head has arrived.
fn parse_head(raw: &[u8]) -> Read1<Option<(Request, usize, Framing)>> {
    let mut slots = [httparse::EMPTY_HEADER; HEADER_LIMIT];
    let mut head = httparse::Request::new(&mut slots);
    let used = match head.parse(raw) {
        Ok(httparse::Status::Complete(used)) => used,
        Ok(httparse::Status::Partial) => return Ok(None),
        Err(httparse::Error::TooManyHeaders) => return Err(Refusal::Status(431, "the request has too many headers")),
        Err(_) => return bad("the request is malformed"),
    };
    // A line may end in a bare line feed, says the parser, and a proxy may say
    // it does not.
    if raw[..used].iter().enumerate().any(|(i, b)| *b == b'\n' && (i == 0 || raw[i - 1] != b'\r')) {
        return bad("the request is malformed");
    }
    let headers: Pairs = head
        .headers
        .iter()
        .map(|h| (h.name.to_ascii_lowercase(), blank_trimmed(&String::from_utf8_lossy(h.value)).to_string()))
        .collect();
    let all = |name: &str| headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    let modern = head.version == Some(1);
    if all("host").len() > 1 || modern && all("host").is_empty() {
        return bad("the request needs one host header");
    }
    // Two readings of where a body ends let one request hide inside another,
    // so anything but a single plain answer is refused.
    let framing = match (all("transfer-encoding").as_slice(), all("content-length").as_slice()) {
        ([], []) => Framing::Length(0),
        ([], [n]) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            Framing::Length(n.parse().unwrap_or(usize::MAX))
        }
        ([te], []) if modern && te.eq_ignore_ascii_case("chunked") => Framing::Chunked,
        _ => return bad("the request does not say plainly how long its body is"),
    };
    let target = head.path.unwrap_or_default();
    let target = match target.split_once("://") {
        Some((_, rest)) if !target.starts_with('/') => match rest.find(['/', '?']) {
            Some(at) if rest[at..].starts_with('/') => &rest[at..],
            _ => "/",
        },
        _ => target,
    };
    if !target.starts_with('/') {
        return bad("the request path does not start with /");
    }
    if target.contains('#') {
        return bad("the request path holds a fragment");
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let connection = all("connection").join(",").to_ascii_lowercase();
    let says = |word: &str| connection.split(',').any(|c| c.trim() == word);
    let request = Request {
        method: head.method.unwrap_or_default().to_string(),
        path: plain_path(path),
        query: pairs(query),
        keep_alive: if modern { !says("close") } else { says("keep-alive") },
        headers,
        body: String::new(),
    };
    Ok(Some((request, used, framing)))
}

/// Without the blanks HTTP allows round a value. Unicode has more of them, and
/// taking those off would read a value that no proxy in front saw.
pub fn blank_trimmed(text: &str) -> &str {
    text.trim_matches([' ', '\t'])
}

/// A path with nothing encoded that has no need to be, as RFC 3986 section
/// 6.2.2.2 has it. A check such as "does it start with /admin" then sees what
/// the router sees.
fn plain_path(path: &str) -> String {
    let mut parts = path.split('%');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let code = part.get(..2).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        match code.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') => {
                out.push(b as char);
                out += &part[2..];
            }
            _ => {
                out.push('%');
                out += part;
            }
        }
    }
    out
}

/// Percent-encoding undone. A stray `%` stands for itself.
pub fn decode(text: &str) -> String {
    let raw = text.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
        match (raw[i], hex(raw.get(i + 1)), hex(raw.get(i + 2))) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// `a=1&b=2`, as a query string and a form both write it.
pub fn pairs(text: &str) -> Pairs {
    text.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (name, value) = p.split_once('=').unwrap_or((p, ""));
            (decode(&name.replace('+', " ")), decode(&value.replace('+', " ")))
        })
        .collect()
}

/// Whether a header can be written without ending the line it sits on.
pub fn header_fits(name: &str, value: &str) -> bool {
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    !name.is_empty() && name.bytes().all(token) && !value.bytes().any(|b| (b < 32 && b != b'\t') || b == 127)
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        421 => "Misdirected Request",
        416 => "Range Not Satisfiable",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// How the bytes after a head are measured.
pub enum Length {
    Known(u64),
    Chunked,
    /// A status that never has a body.
    None,
}

pub fn write_head(to: &mut impl Write, status: u16, headers: &[(String, String)], length: Length, keep: bool) -> io::Result<()> {
    let mut out = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (name, value) in headers {
        out += &format!("{name}: {value}\r\n");
    }
    match length {
        Length::Known(n) => out += &format!("content-length: {n}\r\n"),
        Length::Chunked => out += "transfer-encoding: chunked\r\n",
        Length::None => {}
    }
    out += "x-content-type-options: nosniff\r\n";
    out += &format!("date: {}\r\n", httpdate::fmt_http_date(std::time::SystemTime::now()));
    out += if keep { "connection: keep-alive\r\n\r\n" } else { "connection: close\r\n\r\n" };
    to.write_all(out.as_bytes())
}

pub fn write_chunk(to: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    to.write_all(format!("{:x}\r\n", bytes.len()).as_bytes())?;
    to.write_all(bytes)?;
    to.write_all(b"\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(raw: &str) -> u16 {
        match parse_head(raw.as_bytes()) {
            Ok(_) => 200,
            Err(Refusal::Status(status, _)) => status,
            Err(Refusal::Gone) => 0,
        }
    }

    #[test]
    fn a_head_splits_into_its_parts() {
        let raw = "GET /a%2Fb/c?q=x+y&q=%C3%A9&flag HTTP/1.1\r\nHost: h\r\nX-One: 1\r\n\r\nrest";
        let (r, used, _) = parse_head(raw.as_bytes()).unwrap().unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), used), ("GET", "/a%2Fb/c", raw.len() - 4));
        let q = |n: &str, v: &str| (n.to_string(), v.to_string());
        assert_eq!(r.query, vec![q("q", "x y"), q("q", "é"), q("flag", "")]);
        assert_eq!(r.header("x-one"), Some("1"));
        assert!(r.keep_alive);
        assert!(parse_head(b"GET / HTTP/1.1\r\nHost:").unwrap().is_none());
    }

    #[test]
    fn a_body_with_two_lengths_is_refused() {
        let with = |headers: &str| status(&format!("POST / HTTP/1.1\r\nHost: h\r\n{headers}\r\n"));
        assert_eq!(with("Content-Length: 3\r\n"), 200);
        assert_eq!(with("Transfer-Encoding: chunked\r\n"), 200);
        assert_eq!(with("Content-Length: 3\r\nTransfer-Encoding: chunked\r\n"), 400);
        assert_eq!(with("Content-Length: 3\r\nContent-Length: 4\r\n"), 400);
        assert_eq!(with("Content-Length: +3\r\n"), 400);
        assert_eq!(with("Transfer-Encoding: gzip, chunked\r\n"), 400);
        assert_eq!(status("GET / HTTP/1.1\r\n\r\n"), 400);
        assert_eq!(status("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n"), 400);
    }

    /// What a proxy in front reads differently is where a request can hide.
    #[test]
    fn a_head_two_readers_would_split_differently_is_refused() {
        let post = |headers: &str| status(&format!("POST / HTTP/1.1\r\nHost: h\r\n{headers}\r\n"));
        assert_eq!(post("X: a\nTransfer-Encoding: chunked\r\n"), 400);
        assert_eq!(status("GET / HTTP/1.1\nHost: h\n\n"), 400);
        for space in ['\u{85}', '\u{a0}', '\u{2000}'] {
            assert_eq!(post(&format!("Transfer-Encoding: chunked{space}\r\n")), 400);
            assert_eq!(post(&format!("Content-Length: {space}3\r\n")), 400);
        }
        assert_eq!(status("GET / HTTP/1.0\r\nHost: a\r\nHost: b\r\n\r\n"), 400);
        assert_eq!(status("GET /a#/b HTTP/1.1\r\nHost: h\r\n\r\n"), 400);
    }

    #[test]
    fn a_path_has_one_spelling() {
        let path = |target: &str| {
            let raw = format!("GET {target} HTTP/1.1\r\nHost: h\r\n\r\n");
            parse_head(raw.as_bytes()).unwrap().unwrap().0.path
        };
        assert_eq!(path("/%61dmin/%7e%2Fx%20"), "/admin/~%2Fx%20");
        assert_eq!(path("http://h/a?b"), "/a");
        assert_eq!(path("http://h?/admin"), "/");
        assert_eq!(path("http://h"), "/");
    }

    #[test]
    fn a_header_cannot_smuggle_in_another() {
        assert!(header_fits("x-a", "fine, really"));
        assert!(!header_fits("x-a", "1\r\nset-cookie: b"));
        assert!(!header_fits("x-a", "1\n"));
        assert!(!header_fits("x a", "1"));
        assert!(!header_fits("x-a:", "1"));
        assert!(!header_fits("", "1"));
    }

    #[test]
    fn encoding_and_decoding_agree() {
        assert_eq!(encode("a b/é"), "a%20b%2F%C3%A9");
        assert_eq!(decode("a%20b%2F%C3%A9"), "a b/é");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz%2"), "%zz%2");
    }
}
