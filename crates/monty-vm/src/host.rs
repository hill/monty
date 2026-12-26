//! What answers a host service when nothing is provided: files, the
//! network, the clock and the process.

use crate::builtins::Builtin;
use crate::machine::check_interrupt;
use crate::media;
use crate::native::{Host, NativeFn};
use crate::ops::seconds;
use crate::stream::{pause, Stream};
use crate::text::duration;
use crate::value::{Object, Shape};
use crate::{Error, Result, Value};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore};
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{BufRead, ErrorKind, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// Files in memory, written in monty so that it is a layer like any other.
pub const SOURCE: &str = r#"
native fn glob(pattern: str, paths: str[]) -> str[]
native fn bytes(text: str) -> num[]

fn text_of(held: Map[str, str], path: str) -> str {
  if not held.has(path) {
    fail("no such file: ${path}")
  }
  return held[path]
}

layer MemFs(held: Map[str, str]): Fs {
  fn read(path: str) -> str => text_of(held, path)
  fn read_bytes(path: str) -> num[] => bytes(text_of(held, path))
  fn write(path: str, text: str) -> nil {
    held[path] = text
  }
  fn exists(path: str) -> bool {
    let folder = if path.ends_with("/") { path } else { path + "/" }
    return held.has(path) or held.keys().any(fn(p: str) => p.starts_with(folder))
  }
  fn files(pattern: str) -> str[] => glob(pattern, held.keys())
}
"#;

const MATCH: glob::MatchOptions = glob::MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: true,
};

fn pattern(text: &str) -> Result<glob::Pattern> {
    glob::Pattern::new(text).map_err(|e| Error::new(format!("bad file pattern: {e}"), 0))
}

pub static NATIVES: &[(&str, NativeFn)] = &[
    ("glob", |_, a| {
        let p = pattern(a[0].as_str()?)?;
        let mut paths = a[1].to_values()?;
        paths.retain(|v| v.as_str().is_ok_and(|s| p.matches_with(s, MATCH)));
        paths.sort_by(|a, b| a.as_str().unwrap_or("").cmp(b.as_str().unwrap_or("")));
        Ok(Value::list(paths))
    }),
    ("bytes", |_, a| Ok(Value::nums(a[0].as_str()?.bytes().map(f64::from).collect()))),
];

static OPS: &[(&str, Builtin)] = &[
    ("Fs", Builtin::new("read", "path", |_, a| {
        let path = a[0].as_str()?;
        let text =
            String::from_utf8(load(path)?).map_err(|_| Error::new(format!("{path} is not UTF-8 text"), 0))?;
        // Every line ends one way inside a program, whoever wrote the file.
        Ok(Value::str(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text }))
    })),
    ("Fs", Builtin::new("read_bytes", "path", |_, a| {
        Ok(Value::nums(load(a[0].as_str()?)?.into_iter().map(f64::from).collect()))
    })),
    ("Fs", Builtin::new("write", "path text", |_, a| {
        let (path, text) = (a[0].as_str()?, a[1].as_str()?);
        let at = expand(path);
        let made = at.parent().map_or(Ok(()), std::fs::create_dir_all);
        match made.and_then(|()| std::fs::write(&at, text)) {
            Ok(()) => Ok(Value::Nil),
            Err(e) => err(format!("could not write {path}: {}", reason(&e))),
        }
    })),
    ("Fs", Builtin::new("exists", "path", |_, a| Ok(Value::Bool(expand(a[0].as_str()?).exists())))),
    ("Fs", Builtin::new("files", "pattern", |_, a| {
        Ok(Value::list(files(a[0].as_str()?)?.into_iter().map(Value::str).collect()))
    })),
    ("Net", Builtin::new("connect", "host port timeout? tls?", |_, a| connect(a))),
    ("Net", Builtin::new("serve", "port", |_, a| serve(&a[0]))),
    ("Clock", Builtin::new("now", "", |_, _| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(Value::Num(now.as_secs_f64()))
    })),
    ("Clock", Builtin::new("sleep", "time", |_, a| {
        pause(seconds(&a[0]).unwrap_or(0.0))?;
        Ok(Value::Nil)
    })),
    ("Proc", Builtin::new("args", "", |m, _| {
        Ok(Value::list(m.args.iter().map(|a| Value::str(a.as_str())).collect()))
    })),
    ("Proc", Builtin::new("env", "name", |_, a| Ok(Value::opt(std::env::var(a[0].as_str()?).ok().map(Value::str))))),
    ("Proc", Builtin::new("sh", "command", |_, a| {
        let out = std::process::Command::new("sh")
            .args(["-c", a[0].as_str()?])
            .output()
            .map_err(|e| Error::new(format!("could not start a shell: {}", reason(&e)), 0))?;
        let text = |b: &[u8]| Value::str(String::from_utf8_lossy(b).into_owned());
        let code = Value::Num(out.status.code().unwrap_or(-1).into());
        Ok(Value::record(&Shape::new(&["code", "out", "err"]), vec![code, text(&out.stdout), text(&out.stderr)]))
    })),
    ("Random", Builtin::new("next", "", |m, _| Ok(Value::Num(m.rng.random())))),
];

pub fn op(service: &str, name: &str) -> Option<&'static Builtin> {
    if service == "Model" {
        return media::OPS.iter().find(|b| b.name == name);
    }
    OPS.iter().find(|(s, b)| *s == service && b.name == name).map(|(_, b)| b)
}

pub fn is_service(name: &str) -> bool {
    name == "Model" || OPS.iter().any(|(s, _)| *s == name)
}

// ---- files -----------------------------------------------------------

/// An operating system's reason, without the number it adds.
pub(crate) fn reason(e: &std::io::Error) -> String {
    e.to_string().split(" (os error").next().unwrap_or_default().to_lowercase()
}

pub(crate) fn expand(path: &str) -> PathBuf {
    match (path.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            PathBuf::from(home).join(rest.trim_start_matches('/'))
        }
        _ => path.into(),
    }
}

fn load(path: &str) -> Result<Vec<u8>> {
    std::fs::read(expand(path)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::new(format!("no such file: {path}"), 0),
        _ => Error::new(format!("could not read {path}: {}", reason(&e)), 0),
    })
}

fn files(text: &str) -> Result<Vec<String>> {
    let found = glob::glob_with(text, MATCH).map_err(|e| Error::new(format!("bad file pattern: {e}"), 0))?;
    let mut out: Vec<String> = found.flatten().map(|p| p.to_string_lossy().into_owned()).collect();
    // The walk drops a leading ./ that the author wrote.
    if text.starts_with("./") {
        out.iter_mut().filter(|p| !p.starts_with("./")).for_each(|p| p.insert_str(0, "./"));
    }
    out.sort();
    Ok(out)
}

pub fn stdin() -> Value {
    Value::object(Stream::new("stdin", |_| {
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(Value::str(line.trim_end_matches(['\r', '\n'])))),
            Err(e) => {
                check_interrupt()?;
                err(format!("could not read standard input: {}", reason(&e)))
            }
        }
    }))
}

/// Lines added to a file from now on.
pub fn tail(path: &str) -> Result<Value> {
    let at = expand(path);
    if !at.exists() {
        return err(format!("no such file: {path}"));
    }
    let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let broken = |e: std::io::Error| Error::new(format!("could not follow the file: {}", reason(&e)), 0);
    let mut file = None;
    let mut line = vec![];
    Ok(Value::object(Stream::new(format!("tail {name}"), move |_| {
        if file.is_none() {
            let mut f = std::fs::File::open(&at).map_err(broken)?;
            f.seek(SeekFrom::End(0)).map_err(broken)?;
            file = Some(std::io::BufReader::new(f));
        }
        let Some(f) = &mut file else { return Ok(None) };
        loop {
            f.read_until(b'\n', &mut line).map_err(broken)?;
            if line.last() == Some(&b'\n') {
                let whole = String::from_utf8_lossy(&line).into_owned();
                line.clear();
                return Ok(Some(Value::str(whole.trim_end_matches(['\r', '\n']))));
            }
            pause(0.2)?;
        }
    })))
}

/// Each path that starts to match a pattern, those already there first.
pub fn watch(text: &str) -> Value {
    let text = text.to_string();
    let mut seen: HashSet<String> = HashSet::new();
    let mut ready: Vec<String> = vec![];
    Value::object(Stream::new(format!("watch {text}"), move |_| loop {
        if let Some(path) = ready.pop() {
            return Ok(Some(Value::str(path)));
        }
        ready = files(&text)?.into_iter().filter(|p| seen.insert(p.clone())).collect();
        ready.reverse();
        if ready.is_empty() {
            pause(0.5)?;
        }
    }))
}

// ---- sockets ---------------------------------------------------------

/// How often a wait looks up for an interrupt.
const LOOK_UP: Duration = Duration::from_millis(100);

/// One conversation. Every reader shares one buffer, so a program can read a
/// header line, then a counted body, then lines again.
///
/// A package that speaks a protocol of its own takes the wire out of a
/// program's socket with `take`, and may talk over it on another thread.
pub struct Socket(Rc<RefCell<Wire>>);

/// The far end of a conversation, and what has arrived and not been read. The
/// methods a package uses name a moment to give up at.
pub struct Wire {
    stream: Option<Link>,
    label: String,
    /// How long a read waits before it fails.
    patience: Option<f64>,
    waiting: Vec<u8>,
    /// The start of a character whose other bytes have not arrived.
    partial: Vec<u8>,
}

/// How the bytes travel.
enum Link {
    Plain(TcpStream),
    Secure(Box<ClientConnection>, TcpStream),
}

impl Link {
    fn fd(&self) -> RawFd {
        match self {
            Link::Plain(tcp) | Link::Secure(_, tcp) => tcp.as_raw_fd(),
        }
    }

    fn send(&mut self, mut bytes: &[u8], until: Option<Instant>) -> std::result::Result<(), Cut> {
        match self {
            Link::Plain(tcp) => {
                while !bytes.is_empty() {
                    let n = patiently(tcp, until, |tcp| tcp.write(bytes))?;
                    bytes = &bytes[n..];
                }
            }
            Link::Secure(tls, tcp) => {
                // A connection queues only so much before it has to go out.
                for piece in bytes.chunks(16384) {
                    tls.writer().write_all(piece).map_err(Cut::lost)?;
                    while tls.wants_write() {
                        patiently(tcp, until, |tcp| tls.write_tls(tcp))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Moves what has arrived into `out`. The descriptor has to be ready.
    fn receive(&mut self, out: &mut Vec<u8>) -> std::io::Result<Arrived> {
        match self {
            Link::Plain(tcp) => {
                let mut chunk = [0; 16384];
                let n = tcp.read(&mut chunk)?;
                out.extend(&chunk[..n]);
                Ok(if n > 0 { Arrived::Bytes } else { Arrived::End })
            }
            Link::Secure(tls, tcp) => {
                let open = pull(tls, tcp)?;
                match drain(tls, out)? {
                    Arrived::Part if !open => Ok(Arrived::End),
                    arrived => Ok(arrived),
                }
            }
        }
    }

    /// What was decrypted earlier and not read yet, such as an answer that
    /// came with the end of the handshake.
    fn held(&mut self, out: &mut Vec<u8>) -> std::io::Result<Arrived> {
        match self {
            Link::Plain(_) => Ok(Arrived::Part),
            Link::Secure(tls, _) => drain(tls, out),
        }
    }
}

/// Why a conversation could not go on.
#[derive(Debug)]
pub enum Cut {
    /// The moment to give up at came first.
    Late,
    /// The far end hung up.
    Closed,
    Lost(String),
    /// The program itself has to stop.
    Stopped(Error),
}

impl Cut {
    fn lost(e: std::io::Error) -> Cut {
        Cut::Lost(reason(&e))
    }
}

/// Writes once, looking up now and then for an interrupt while the far end
/// is not reading.
fn patiently(
    tcp: &mut TcpStream,
    until: Option<Instant>,
    mut write: impl FnMut(&mut TcpStream) -> std::io::Result<usize>,
) -> std::result::Result<usize, Cut> {
    loop {
        check_interrupt().map_err(Cut::Stopped)?;
        let left = until.map_or(LOOK_UP, |u| u.saturating_duration_since(Instant::now()).min(LOOK_UP));
        if left.is_zero() {
            return Err(Cut::Late);
        }
        tcp.set_write_timeout(Some(left)).map_err(Cut::lost)?;
        match write(tcp) {
            Ok(0) => return Err(Cut::Closed),
            Ok(n) => return Ok(n),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(Cut::lost(e)),
        }
    }
}

enum Arrived {
    Bytes,
    /// Some of a record, with nothing to read until the rest comes.
    Part,
    End,
}

fn drain(tls: &mut ClientConnection, out: &mut Vec<u8>) -> std::io::Result<Arrived> {
    let before = out.len();
    let mut chunk = [0; 16384];
    loop {
        let rest = match tls.reader().read(&mut chunk) {
            Ok(n) if n > 0 => {
                out.extend(&chunk[..n]);
                continue;
            }
            Ok(_) => Arrived::End,
            Err(e) => match e.kind() {
                ErrorKind::WouldBlock => Arrived::Part,
                // Many servers hang up without saying goodbye.
                ErrorKind::UnexpectedEof => Arrived::End,
                _ => return Err(e),
            },
        };
        return Ok(if out.len() > before { Arrived::Bytes } else { rest });
    }
}

fn flush(tls: &mut ClientConnection, tcp: &mut TcpStream) -> std::io::Result<()> {
    while tls.wants_write() {
        tls.write_tls(tcp)?;
    }
    Ok(())
}

fn mistrust(e: &rustls::Error) -> String {
    use rustls::CertificateError as Bad;
    let rustls::Error::InvalidCertificate(bad) = e else { return e.to_string() };
    match bad {
        Bad::Expired | Bad::ExpiredContext { .. } => "its certificate has expired",
        Bad::NotValidForName | Bad::NotValidForNameContext { .. } => "its certificate is for another name",
        _ => "its certificate is not one the mozilla roots vouch for",
    }
    .into()
}

/// Reads once from the network. False when the far end has closed.
fn pull(tls: &mut ClientConnection, tcp: &mut TcpStream) -> std::io::Result<bool> {
    let n = tls.read_tls(tcp)?;
    let state = tls.process_new_packets().map_err(|e| std::io::Error::other(mistrust(&e)));
    // An alert that says what went wrong is worth sending, and nothing is
    // lost when it does not arrive.
    let sent = flush(tls, tcp);
    state?;
    sent?;
    Ok(n > 0)
}

/// Agrees on a key with the far end, and checks its certificate against the
/// Mozilla roots.
fn secure(host: &str, mut tcp: TcpStream, wait: f64) -> std::io::Result<Link> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    let config = CONFIG.get_or_init(|| {
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let versions = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions();
        let versions = versions.expect("the provider has a cipher for each version");
        Arc::new(versions.with_root_certificates(roots).with_no_client_auth())
    });
    let name = ServerName::try_from(host.to_string()).map_err(std::io::Error::other)?;
    let mut tls = ClientConnection::new(config.clone(), name).map_err(std::io::Error::other)?;
    flush(&mut tls, &mut tcp)?;
    while tls.is_handshaking() {
        let answered = ready(tcp.as_raw_fd(), Some(wait)).map_err(|e| std::io::Error::other(e.message))?;
        if !answered {
            return Err(ErrorKind::TimedOut.into());
        }
        if !pull(&mut tls, &mut tcp)? && tls.is_handshaking() {
            return Err(std::io::Error::other("it hung up before a key was agreed"));
        }
    }
    Ok(Link::Secure(Box::new(tls), tcp))
}

/// Waits until a descriptor has something to read, looking up now and then
/// for an interrupt. False once the time is over.
pub(crate) fn ready(fd: RawFd, patience: Option<f64>) -> Result<bool> {
    let end = patience.map(|s| Instant::now() + Duration::from_secs_f64(s.clamp(0.0, 1e9)));
    loop {
        check_interrupt()?;
        let left = end.map_or(100, |e| e.saturating_duration_since(Instant::now()).as_millis().min(100) as i32);
        let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // Safety: one valid pollfd, and the count says one.
        if unsafe { libc::poll(&mut poll, 1, left) } > 0 {
            return Ok(true);
        }
        if end.is_some_and(|e| Instant::now() >= e) {
            return Ok(false);
        }
    }
}

fn port(v: &Value) -> Result<u16> {
    match v {
        Value::Num(n) if n.fract() == 0.0 && (0.0..=65535.0).contains(n) => Ok(*n as u16),
        _ => err("a port is a whole number from 0 to 65535"),
    }
}

fn connect(a: &[Value]) -> Result<Value> {
    let (host, port) = (a[0].as_str()?, port(&a[1])?);
    let wait = seconds(&a[2]).unwrap_or(30.0).clamp(0.001, 1e9);
    match Wire::open(host, port, matches!(a[3], Value::Bool(true)), Instant::now() + Duration::from_secs_f64(wait)) {
        Ok(wire) => Ok(Socket::new(Wire { patience: Some(wait), ..wire })),
        Err(Cut::Stopped(e)) => Err(e),
        Err(Cut::Lost(why)) => err(why),
        Err(Cut::Late | Cut::Closed) => err(format!("could not connect to {host}:{port}: timed out")),
    }
}

fn serve(v: &Value) -> Result<Value> {
    let port = port(v)?;
    // This machine only. Opening a port to the world is a proxy's work.
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| Error::new(format!("could not serve on port {port}: {}", reason(&e)), 0))?;
    Ok(Value::object(Stream::new(format!("serve {port}"), move |_| {
        loop {
            ready(listener.as_raw_fd(), None)?;
            match listener.accept() {
                Ok((stream, from)) => return Ok(Some(Socket::new(Wire::over(Link::Plain(stream), from.to_string())))),
                // Whoever knocked left before the door was open.
                Err(e) if matches!(e.kind(), ErrorKind::ConnectionAborted | ErrorKind::Interrupted) => {}
                Err(e) => return err(format!("could not accept a connection: {}", reason(&e))),
            }
        }
    })))
}

impl Wire {
    fn over(stream: Link, label: String) -> Wire {
        Wire { stream: Some(stream), label, patience: None, waiting: vec![], partial: vec![] }
    }

    /// Connects, with TLS when `secret`. A `Cut::Lost` says what could not be
    /// done and to whom.
    pub fn open(host: &str, port: u16, secret: bool, until: Instant) -> std::result::Result<Wire, Cut> {
        let label = format!("{host}:{port}");
        let fail = |e: std::io::Error| Cut::Lost(format!("could not connect to {label}: {}", reason(&e)));
        let left = || until.saturating_duration_since(Instant::now());
        let mut last = std::io::Error::other("the name has no address");
        for at in (host, port).to_socket_addrs().map_err(fail)? {
            if left().is_zero() {
                return Err(Cut::Late);
            }
            let tcp = match TcpStream::connect_timeout(&at, left()) {
                Ok(tcp) => tcp,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            if !secret {
                return Ok(Wire::over(Link::Plain(tcp), label));
            }
            let link = secure(host, tcp, left().as_secs_f64());
            check_interrupt().map_err(Cut::Stopped)?;
            return match link {
                Ok(link) => Ok(Wire::over(link, label)),
                Err(e) if e.kind() == ErrorKind::TimedOut => Err(Cut::Late),
                Err(e) => Err(Cut::Lost(format!("could not secure the connection to {label}: {}", reason(&e)))),
            };
        }
        if last.kind() == ErrorKind::TimedOut { Err(Cut::Late) } else { Err(fail(last)) }
    }

    /// The far end, as messages name it.
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    /// A second hold on the connection. Shutting that down wakes a thread
    /// that is waiting on this one.
    pub fn handle(&self) -> Option<TcpStream> {
        match self.stream.as_ref()? {
            Link::Plain(tcp) | Link::Secure(_, tcp) => tcp.try_clone().ok(),
        }
    }

    /// Sends all of it. After an error some may have gone, so the
    /// conversation is only good for closing.
    pub fn send_by(&mut self, bytes: &[u8], until: Instant) -> std::result::Result<(), Cut> {
        let Some(stream) = &mut self.stream else { return Err(Cut::Closed) };
        stream.send(bytes, Some(until))
    }

    /// Takes exactly `n` bytes. After an error they are still in the buffer.
    pub fn take_by(&mut self, n: usize, until: Instant) -> std::result::Result<Vec<u8>, Cut> {
        while self.waiting.len() < n {
            self.fill_by(until)?;
        }
        Ok(self.waiting.drain(..n).collect())
    }

    /// Takes a line, without its ending.
    pub(crate) fn line_by(&mut self, until: Instant) -> std::result::Result<Vec<u8>, Cut> {
        let mut looked = 0;
        loop {
            if let Some(at) = self.waiting[looked..].iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.waiting.drain(..=looked + at).collect();
                line.truncate(line.trim_ascii_end().len());
                return Ok(line);
            }
            looked = self.waiting.len();
            self.fill_by(until)?;
        }
    }

    /// Takes everything up to the far end's close.
    pub(crate) fn rest_by(&mut self, until: Instant) -> std::result::Result<Vec<u8>, Cut> {
        loop {
            match self.fill_by(until) {
                Ok(()) => {}
                Err(Cut::Closed) => return Ok(std::mem::take(&mut self.waiting)),
                Err(e) => return Err(e),
            }
        }
    }

    /// Up to the first `n` bytes that have already arrived, left where they
    /// are. It is an error when the far end has gone.
    pub fn peek(&mut self, n: usize) -> std::result::Result<Vec<u8>, Cut> {
        loop {
            match self.fill_by(Instant::now()) {
                Ok(()) => {}
                Err(Cut::Late) => return Ok(self.waiting.iter().take(n).copied().collect()),
                Err(e) => return Err(e),
            }
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<Value> {
        let Some(stream) = &mut self.stream else { return err("the socket is closed") };
        match stream.send(bytes, None) {
            Ok(()) => Ok(Value::Nil),
            Err(Cut::Stopped(e)) => Err(e),
            Err(Cut::Lost(why)) => err(format!("send to {} failed: {why}", self.label)),
            Err(Cut::Closed | Cut::Late) => err(format!("send to {} failed: it hung up", self.label)),
        }
    }

    /// Adds what has arrived to the buffer. False at the far end's close.
    fn fill(&mut self) -> Result<bool> {
        let Some(stream) = &mut self.stream else { return Ok(false) };
        let mut arrived = stream.held(&mut self.waiting);
        loop {
            match arrived {
                Ok(Arrived::Bytes) => return Ok(true),
                Ok(Arrived::End) => return Ok(false),
                Ok(Arrived::Part) => {}
                Err(e) => return err(format!("read from {} failed: {}", self.label, reason(&e))),
            }
            if !ready(stream.fd(), self.patience)? {
                return err(format!("{} sent nothing for {}", self.label, duration(self.patience.unwrap_or(0.0))));
            }
            arrived = stream.receive(&mut self.waiting);
        }
    }

    pub fn close(&mut self) {
        if let Some(Link::Secure(mut tls, mut tcp)) = self.stream.take() {
            // The far end may have gone already.
            tls.send_close_notify();
            let _ = flush(&mut tls, &mut tcp);
        }
    }

    /// Adds what has arrived to the buffer, waiting no later than `until`.
    fn fill_by(&mut self, until: Instant) -> std::result::Result<(), Cut> {
        let Some(stream) = &mut self.stream else { return Err(Cut::Closed) };
        let mut arrived = stream.held(&mut self.waiting);
        loop {
            match arrived.map_err(Cut::lost)? {
                Arrived::Bytes => return Ok(()),
                Arrived::End => return Err(Cut::Closed),
                Arrived::Part => {}
            }
            let left = until.saturating_duration_since(Instant::now()).as_secs_f64();
            if !ready(stream.fd(), Some(left)).map_err(Cut::Stopped)? {
                return Err(Cut::Late);
            }
            arrived = stream.receive(&mut self.waiting);
        }
    }

    fn exactly(&mut self, n: usize) -> Result<Vec<u8>> {
        while self.waiting.len() < n {
            if !self.fill()? {
                return err(format!("{} closed after {} of {n} bytes", self.label, self.waiting.len()));
            }
        }
        Ok(self.waiting.drain(..n).collect())
    }

    fn line(&mut self) -> Result<Option<Value>> {
        let mut looked = 0;
        loop {
            if let Some(at) = self.waiting[looked..].iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.waiting.drain(..=looked + at).collect();
                while matches!(line.last(), Some(b'\n' | b'\r')) {
                    line.pop();
                }
                return Ok(Some(self.decode(line)));
            }
            looked = self.waiting.len();
            if !self.fill()? {
                if self.waiting.is_empty() {
                    return Ok(None);
                }
                let rest = std::mem::take(&mut self.waiting);
                return Ok(Some(self.decode(rest)));
            }
        }
    }

    fn decode(&mut self, bytes: Vec<u8>) -> Value {
        let mut all = std::mem::take(&mut self.partial);
        all.extend(bytes);
        let lead = (1..=all.len().min(3)).map(|back| all.len() - back).find(|at| all[*at] >= 0xc0);
        if let Some(at) = lead {
            if std::str::from_utf8(&all[at..]).is_err_and(|e| e.error_len().is_none()) {
                self.partial = all.split_off(at);
            }
        }
        Value::str(String::from_utf8_lossy(&all).into_owned())
    }
}

impl Socket {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(wire: Wire) -> Value {
        Value::object(Socket(Rc::new(RefCell::new(wire))))
    }

    /// Takes the conversation over. The program's socket is closed until
    /// `put` gives it back.
    pub fn take(&self) -> Wire {
        let mut wire = self.0.borrow_mut();
        let closed = Wire { stream: None, label: wire.label.clone(), patience: wire.patience, waiting: vec![], partial: vec![] };
        std::mem::replace(&mut wire, closed)
    }

    pub fn put(&self, wire: Wire) {
        *self.0.borrow_mut() = wire;
    }
}

impl Object for Socket {
    fn type_name(&self) -> &str {
        "Socket"
    }

    fn present(&self) -> String {
        format!("<socket {}>", self.0.borrow().label)
    }

    fn method(&self, _: &mut dyn Host, name: &str, args: &[Value]) -> Result<Value> {
        let mut wire = self.0.borrow_mut();
        match (name, args) {
            ("send", [text]) => wire.send(text.as_str()?.as_bytes()),
            ("send_raw", [bytes]) => {
                let byte = |n: f64| (0.0..256.0).contains(&n).then_some(n as u8);
                match bytes.to_nums()?.into_iter().map(byte).collect::<Option<Vec<u8>>>() {
                    Some(bytes) => wire.send(&bytes),
                    None => err("send_raw wants numbers from 0 to 255"),
                }
            }
            ("read", [n]) => {
                let bytes = wire.exactly(n.as_count("read's count")?)?;
                Ok(wire.decode(bytes))
            }
            ("read_raw", [n]) => {
                let bytes = wire.exactly(n.as_count("read_raw's count")?)?;
                Ok(Value::nums(bytes.into_iter().map(f64::from).collect()))
            }
            ("read_line", []) => Ok(Value::opt(wire.line()?)),
            ("read_all", []) => {
                while wire.fill()? {}
                let all = std::mem::take(&mut wire.waiting);
                Ok(wire.decode(all))
            }
            ("lines", [] | [_]) => {
                let (inner, idle) = (self.0.clone(), args.first().and_then(seconds));
                Ok(Value::object(Stream::new(format!("lines {}", wire.label), move |_| {
                    let mut wire = inner.borrow_mut();
                    wire.patience = idle;
                    wire.line()
                })))
            }
            ("close", []) => {
                wire.close();
                Ok(Value::Nil)
            }
            _ => err(format!("<socket {}> has no method '{name}'", wire.label)),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
