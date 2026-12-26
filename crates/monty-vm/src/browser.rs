//! What answers a host service in a page. Files are held in memory, the clock
//! and the entropy come from whoever embeds the machine, and the rest is
//! refused by name.

use crate::builtins::Builtin;
use crate::memfs::{pattern, MATCH};
use crate::native::Host;
use crate::ops::seconds;
use crate::stream::{pause, Stream};
use crate::value::Object;
use crate::{Error, Result, Value};
use std::any::Any;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// What the page lends the machine. The standard library has no clock on
/// `wasm32-unknown-unknown`, and panics when it is asked for one.
pub struct Outside {
    /// Seconds since 1970.
    pub now: fn() -> f64,
    pub sleep: fn(f64),
    pub random: fn(&mut [u8]),
    pub print: fn(&str),
}

static OUTSIDE: OnceLock<Outside> = OnceLock::new();

/// Called once, before a program runs. The first call wins.
pub fn embed(outside: Outside) {
    let _ = OUTSIDE.set(outside);
}

pub(crate) fn sleep(seconds: f64) {
    if let Some(o) = OUTSIDE.get() {
        (o.sleep)(seconds);
    }
}

pub(crate) fn print(text: &str) {
    if let Some(o) = OUTSIDE.get() {
        (o.print)(text);
    }
}

pub fn random(bytes: &mut [u8]) -> Result<()> {
    match OUTSIDE.get() {
        Some(o) => Ok((o.random)(bytes)),
        None => err("the page has no entropy to give"),
    }
}

static OPS: &[(&str, Builtin)] = &[
    ("Fs", Builtin::new("read", "path", |_, a| {
        let path = a[0].as_str()?;
        let text =
            String::from_utf8(load(path)?).map_err(|_| Error::new(format!("{path} is not UTF-8 text"), 0))?;
        Ok(Value::str(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text }))
    })),
    ("Fs", Builtin::new("read_bytes", "path", |_, a| {
        Ok(Value::nums(load(a[0].as_str()?)?.into_iter().map(f64::from).collect()))
    })),
    ("Fs", Builtin::new("write", "path text", |_, a| {
        let (path, text) = (a[0].as_str()?, a[1].as_str()?);
        match disk::write(path, text) {
            Ok(()) => Ok(Value::Nil),
            Err(e) => err(format!("could not write {path}: {e}")),
        }
    })),
    ("Fs", Builtin::new("exists", "path", |_, a| Ok(Value::Bool(disk::exists(a[0].as_str()?))))),
    ("Fs", Builtin::new("files", "pattern", |_, a| {
        let p = pattern(a[0].as_str()?.trim_start_matches("./"))?;
        let found = disk::names().into_iter().filter(|n| p.matches_with(n, MATCH));
        Ok(Value::list(found.map(Value::str).collect()))
    })),
    ("Net", Builtin::new("connect", "host port timeout? tls?", |_, _| err(refusal("Net")))),
    ("Net", Builtin::new("serve", "port", |_, _| err(refusal("Net")))),
    ("Clock", Builtin::new("now", "", |_, _| match OUTSIDE.get() {
        Some(o) => Ok(Value::Num((o.now)())),
        None => err("the page has no clock"),
    })),
    ("Clock", Builtin::new("sleep", "time", |_, a| {
        pause(seconds(&a[0]).unwrap_or(0.0))?;
        Ok(Value::Nil)
    })),
    ("Proc", Builtin::new("args", "", |m, _| {
        Ok(Value::list(m.args.iter().map(|a| Value::str(a.as_str())).collect()))
    })),
    ("Proc", Builtin::new("env", "name", |_, _| Ok(Value::Missing))),
    ("Proc", Builtin::new("sh", "command", |_, _| err(refusal("Proc")))),
    ("Random", Builtin::new("next", "", |m, _| Ok(Value::Num(m.rng.random())))),
];

pub fn op(service: &str, name: &str) -> Option<&'static Builtin> {
    if service == "Model" {
        return crate::media::OPS.iter().find(|b| b.name == name);
    }
    OPS.iter().find(|(s, b)| *s == service && b.name == name).map(|(_, b)| b)
}

pub fn is_service(name: &str) -> bool {
    name == "Model" || OPS.iter().any(|(s, _)| *s == name)
}

fn refusal(service: &str) -> String {
    let what = match service {
        "Net" => "open a connection",
        "Proc" => "start a process",
        _ => "run a model",
    };
    format!("nothing answers {service} here, because a browser cannot {what}")
}

/// An error for a service a page has no answer for. A program can still
/// provide one.
pub fn answers(service: &str) -> Result<()> {
    match service {
        "Net" | "Model" => Err(Error::new(refusal(service), 0).hint(format!("provide a layer for {service}"))),
        _ => Ok(()),
    }
}

/// Stops a native that would go to the machine itself.
pub fn guard(native: &str, needs: &[std::rc::Rc<str>], built: bool) -> Result<()> {
    match needs.iter().find(|n| matches!(&***n, "Net" | "Model" | "Proc")) {
        Some(service) => err(format!("{native} needs {service}, which a browser has no answer for")),
        None if !built => err(format!("{native} does not run in a browser")),
        None => Ok(()),
    }
}

/// Stands in for a native this build leaves out.
pub fn absent(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    err("this function does not run in a browser")
}

pub(crate) fn reason(e: &std::io::Error) -> String {
    e.to_string().to_lowercase()
}

pub(crate) fn expand(path: &str) -> PathBuf {
    path.into()
}

fn load(path: &str) -> Result<Vec<u8>> {
    disk::read(path).map_err(|_| Error::new(format!("no such file: {path}"), 0))
}

pub fn stdin() -> Value {
    Value::object(Stream::new("stdin", |_| err("a browser has no standard input")))
}

pub fn tail(path: &str) -> Result<Value> {
    err(format!("nothing else writes to {path} in a browser, so there is nothing to follow"))
}

pub fn watch(text: &str) -> Value {
    Value::object(Stream::new(format!("watch {text}"), |_| {
        err("nothing else writes files in a browser, so there is nothing to watch for")
    }))
}

/// Files that last as long as the page's machine does.
pub mod disk {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
    use std::path::Path;
    use std::rc::Rc;
    use std::time::SystemTime;

    type Bytes = Rc<RefCell<Vec<u8>>>;

    thread_local! {
        static HELD: RefCell<BTreeMap<String, Bytes>> = const { RefCell::new(BTreeMap::new()) };
    }

    fn name(path: impl AsRef<Path>) -> String {
        path.as_ref().to_string_lossy().trim_start_matches("./").to_string()
    }

    fn find(path: impl AsRef<Path>) -> Result<Bytes> {
        HELD.with_borrow(|h| h.get(&name(path)).cloned()).ok_or_else(|| ErrorKind::NotFound.into())
    }

    pub fn names() -> Vec<String> {
        HELD.with_borrow(|h| h.keys().cloned().collect())
    }

    pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
        Ok(find(path)?.borrow().clone())
    }

    pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<()> {
        File::create(path)?.write_all(bytes.as_ref())
    }

    /// Whether there is a file of this name, or one inside a folder of it.
    pub fn exists(path: impl AsRef<Path>) -> bool {
        let name = name(path);
        let folder = format!("{}/", name.trim_end_matches('/'));
        names().iter().any(|n| *n == name || n.starts_with(&folder))
    }

    /// A folder is only the start of a file's name.
    pub fn create_dir_all(_: impl AsRef<Path>) -> Result<()> {
        Ok(())
    }

    pub fn metadata(path: impl AsRef<Path>) -> Result<Metadata> {
        File::open(path)?.metadata()
    }

    pub struct Metadata(usize);

    #[allow(clippy::len_without_is_empty)]
    impl Metadata {
        pub fn is_dir(&self) -> bool {
            false
        }

        pub fn len(&self) -> u64 {
            self.0 as u64
        }

        pub fn modified(&self) -> Result<SystemTime> {
            Err(Error::new(ErrorKind::Unsupported, "a file in memory has no time"))
        }
    }

    pub struct File {
        of: Bytes,
        at: std::cell::Cell<usize>,
    }

    impl File {
        pub fn open(path: impl AsRef<Path>) -> Result<File> {
            Ok(File { of: find(path)?, at: Default::default() })
        }

        pub fn create(path: impl AsRef<Path>) -> Result<File> {
            let name = name(path);
            if name.is_empty() || name.ends_with('/') {
                return Err(Error::new(ErrorKind::InvalidInput, "that names a folder"));
            }
            let of = Bytes::default();
            HELD.with_borrow_mut(|h| h.insert(name, of.clone()));
            Ok(File { of, at: Default::default() })
        }

        pub fn metadata(&self) -> Result<Metadata> {
            Ok(Metadata(self.of.borrow().len()))
        }
    }

    impl Read for &File {
        fn read(&mut self, out: &mut [u8]) -> Result<usize> {
            let held = self.of.borrow();
            let n = held.get(self.at.get()..).unwrap_or(&[]).read(out)?;
            self.at.set(self.at.get() + n);
            Ok(n)
        }
    }

    impl Seek for &File {
        fn seek(&mut self, to: SeekFrom) -> Result<u64> {
            let from = |base: usize, by: i64| base.checked_add_signed(by as isize);
            let at = match to {
                SeekFrom::Start(n) => usize::try_from(n).ok(),
                SeekFrom::End(n) => from(self.of.borrow().len(), n),
                SeekFrom::Current(n) => from(self.at.get(), n),
            };
            self.at.set(at.ok_or(ErrorKind::InvalidInput)?);
            Ok(self.at.get() as u64)
        }
    }

    impl Read for File {
        fn read(&mut self, out: &mut [u8]) -> Result<usize> {
            (&*self).read(out)
        }
    }

    impl Seek for File {
        fn seek(&mut self, to: SeekFrom) -> Result<u64> {
            (&*self).seek(to)
        }
    }

    impl Write for File {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            let mut held = self.of.borrow_mut();
            let at = self.at.get();
            if held.len() < at {
                held.resize(at, 0);
            }
            let over = bytes.len().min(held.len() - at);
            held[at..at + over].copy_from_slice(&bytes[..over]);
            held.extend_from_slice(&bytes[over..]);
            self.at.set(at + bytes.len());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }
}

/// Why a conversation could not go on.
#[derive(Debug)]
pub enum Cut {
    Late,
    Closed,
    Lost(String),
    Stopped(Error),
}

type Talk<T> = std::result::Result<T, Cut>;

/// A connection nobody can open here, so that a package that speaks a
/// protocol of its own is written once.
pub enum Wire {}

impl Wire {
    pub fn open(_: &str, _: u16, _: bool, _: Instant) -> Talk<Wire> {
        Err(Cut::Lost(refusal("Net")))
    }

    pub fn label(&self) -> &str {
        match *self {}
    }

    pub fn is_open(&self) -> bool {
        match *self {}
    }

    pub fn handle(&self) -> Option<TcpStream> {
        match *self {}
    }

    pub fn send_by(&mut self, _: &[u8], _: Instant) -> Talk<()> {
        match *self {}
    }

    pub fn take_by(&mut self, _: usize, _: Instant) -> Talk<Vec<u8>> {
        match *self {}
    }

    pub(crate) fn line_by(&mut self, _: Instant) -> Talk<Vec<u8>> {
        match *self {}
    }

    pub(crate) fn rest_by(&mut self, _: Instant) -> Talk<Vec<u8>> {
        match *self {}
    }

    pub fn peek(&mut self, _: usize) -> Talk<Vec<u8>> {
        match *self {}
    }

    pub fn close(&mut self) {
        match *self {}
    }
}

pub struct Socket(Wire);

impl Socket {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(wire: Wire) -> Value {
        Value::object(Socket(wire))
    }

    pub fn take(&self) -> Wire {
        match self.0 {}
    }

    pub fn put(&self, _: Wire) {
        match self.0 {}
    }
}

impl Object for Socket {
    fn type_name(&self) -> &str {
        "Socket"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
