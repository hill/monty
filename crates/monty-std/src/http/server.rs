//! The server. Threads read and write the sockets, and one queue carries
//! each request to the interpreter, because a monty value never leaves the
//! thread that made it.

use super::files;
use super::message::{write_chunk, write_head, Length, Pairs, Peer, Refusal, Request};
use crate::wire::fail;
use monty_vm::native::Host;
use monty_vm::value::Object;
use monty_vm::{check_interrupt, Error, Result, Value};
use std::any::Any;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::io::{self, BufWriter, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(feature = "native")]
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const CONNECTIONS: usize = 256;
const WAITING: usize = 1024;
/// Events a slow listener may fall behind by.
pub const BACKLOG: usize = 64;
const IDLE: Duration = Duration::from_secs(30);
const WRITE_TIME: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_secs(15);
const DRAIN: Duration = Duration::from_secs(5);

/// What to send back, in a form that can cross to another thread.
pub enum Answer {
    Text { status: u16, headers: Pairs, body: String },
    File { status: u16, headers: Pairs, path: PathBuf },
    /// `here` lives as long as the connection does.
    Events { status: u16, headers: Pairs, from: Receiver<String>, here: Arc<()> },
}

struct Job {
    request: Request,
    reply: SyncSender<Answer>,
}

/// How far a visitor has got.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Stage {
    /// Connected, or between two requests, with nothing sent yet.
    Idle,
    /// Part of the way through sending a request.
    Sending,
    /// Waiting for an answer, or reading one.
    Answered,
}

struct Visitor {
    id: usize,
    stream: Arc<TcpStream>,
    stage: Stage,
    since: Instant,
}

struct Shared {
    stopping: AtomicBool,
    /// Threads that have not finished.
    open: AtomicUsize,
    visitors: Mutex<Vec<Visitor>>,
    body_limit: usize,
    /// The names it answers to, or None when it answers to any. Only a server
    /// other machines cannot reach has a reason to ask. A page elsewhere may
    /// point its own name here, and a browser on this machine then lets that
    /// page read every answer.
    names: Option<Vec<String>>,
}

impl Shared {
    fn visitors(&self) -> MutexGuard<'_, Vec<Visitor>> {
        self.visitors.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hangs up on whoever has been idle longest, or failing that on whoever
    /// has taken longest over sending a request. Nobody who is being answered
    /// is cut off. False when there is no one to let go.
    fn shed(&self, visitors: &mut Vec<Visitor>) -> bool {
        let waiting = visitors.iter().enumerate().filter(|(_, v)| v.stage < Stage::Answered);
        let order = |(_, a): &(usize, &Visitor), (_, b): &(usize, &Visitor)| {
            a.stage.partial_cmp(&b.stage).unwrap_or(Ordering::Equal).then(a.since.cmp(&b.since))
        };
        let Some((at, _)) = waiting.min_by(order) else { return false };
        // The thread that reads from it wakes to a closed connection.
        let _ = visitors.swap_remove(at).stream.shutdown(Shutdown::Both);
        true
    }

    /// Finds room for one more. False when everybody is being answered.
    fn admit(&self, id: usize, stream: &Arc<TcpStream>) -> bool {
        let mut visitors = self.visitors();
        if visitors.len() >= CONNECTIONS && !self.shed(&mut visitors) {
            return false;
        }
        visitors.push(Visitor { id, stream: stream.clone(), stage: Stage::Idle, since: Instant::now() });
        true
    }

    /// Notes how far a visitor has got. False once it has been let go.
    fn reached(&self, id: usize, stage: Stage) -> bool {
        let mut visitors = self.visitors();
        let Some(v) = visitors.iter_mut().find(|v| v.id == id) else { return false };
        (v.stage, v.since) = (stage, Instant::now());
        true
    }

    fn answers_to(&self, request: &Request) -> bool {
        let (Some(names), Some(asked)) = (&self.names, request.header("host")) else { return true };
        let name = match asked.strip_prefix('[').and_then(|a| a.split_once(']')) {
            Some((ip, _)) => ip,
            None => asked.split(':').next().unwrap_or_default(),
        };
        let name = name.trim_end_matches('.').to_ascii_lowercase();
        name == "localhost"
            || name.ends_with(".localhost")
            || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
            || names.iter().any(|n| n.eq_ignore_ascii_case(&name))
    }
}

/// A stream of events with a program at the other end of it.
struct Feed {
    pull: Value,
    to: SyncSender<String>,
    /// An event the listener had no room for yet.
    held: Option<String>,
}

pub struct Server {
    shared: Arc<Shared>,
    addr: SocketAddr,
    jobs: Receiver<Job>,
    answer: Value,
    feeds: RefCell<Vec<Feed>>,
}

thread_local! {
    /// Servers this interpreter has to answer for while it waits on anything.
    static LIVE: RefCell<Vec<Rc<Server>>> = const { RefCell::new(Vec::new()) };
}

pub struct Handle(pub Rc<Server>);

impl Object for Handle {
    fn type_name(&self) -> &str {
        "Server"
    }
    fn present(&self) -> String {
        format!("<Server {}>", self.0.url())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Server {
    pub fn start(host: &str, port: u16, body_limit: usize, names: Vec<String>, answer: Value) -> Result<Rc<Server>> {
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| Error::new(format!("cannot serve on {host}: {e}"), 0))?
            .collect();
        let listener = TcpListener::bind(&addrs[..]).map_err(|e| {
            let e2 = Error::new(format!("cannot serve on {host}:{port}: {e}"), 0);
            if e.kind() == io::ErrorKind::AddrInUse { e2.hint("another program has that port, and port 0 picks a free one") } else { e2 }
        })?;
        let addr = listener.local_addr().map_err(|e| Error::new(e.to_string(), 0))?;
        let names = addr.ip().is_loopback().then_some(names);
        let shared = Arc::new(Shared { names, stopping: AtomicBool::new(false), open: AtomicUsize::new(0), visitors: Mutex::default(), body_limit });
        let (queue, jobs) = sync_channel(WAITING);
        let ours = shared.clone();
        std::thread::spawn(move || accept(listener, ours, queue));
        let server = Rc::new(Server { shared, addr, jobs, answer, feeds: RefCell::default() });
        LIVE.with(|l| l.borrow_mut().push(server.clone()));
        Ok(server)
    }

    /// Where a program on this machine reaches it.
    pub fn url(&self) -> String {
        format!("http://{}", self.near())
    }

    fn near(&self) -> SocketAddr {
        let ip = match self.addr.ip() {
            IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
            ip => ip,
        };
        SocketAddr::new(ip, self.addr.port())
    }

    /// Answers what is waiting, or waits up to `patience` for something to.
    pub fn turn(&self, host: &mut dyn Host, patience: Duration) {
        let moved = self.feed(host);
        let wait = match () {
            _ if moved => Duration::ZERO,
            _ if self.feeds.borrow().is_empty() => patience,
            _ => patience.min(Duration::from_millis(20)),
        };
        let mut next = match self.jobs.recv_timeout(wait) {
            Ok(job) => Some(job),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(wait);
                None
            }
        };
        while let Some(job) = next {
            let answer = self.answer(host, &job.request);
            // The visitor may have left while this ran.
            let _ = job.reply.send(answer);
            next = match self.jobs.try_recv() {
                Ok(job) if self.feeds.borrow().is_empty() => Some(job),
                Ok(job) => {
                    let _ = job.reply.send(self.answer(host, &job.request));
                    None
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => None,
            };
        }
    }

    fn answer(&self, host: &mut dyn Host, request: &Request) -> Answer {
        let said = host.call(&self.answer, &[super::request_value(request)]).and_then(|r| self.convert(&r));
        said.unwrap_or_else(|e| {
            // The reason is for whoever runs the server, never for a visitor.
            eprintln!("{} {}: {}", request.method, request.path, loggable(&e.to_string()));
            plain(500, "something went wrong")
        })
    }

    fn convert(&self, response: &Value) -> Result<Answer> {
        let (answer, pull) = super::answer_of(response)?;
        if let Some((pull, to)) = pull {
            self.feeds.borrow_mut().push(Feed { pull, to, held: None });
        }
        Ok(answer)
    }

    /// Moves every stream on by one event, and says whether any moved.
    fn feed(&self, host: &mut dyn Host) -> bool {
        // Taken out first, because pulling an event runs the program, which
        // may come back here.
        let feeds = std::mem::take(&mut *self.feeds.borrow_mut());
        let mut moved = false;
        for mut feed in feeds {
            let event = match feed.held.take() {
                Some(event) => Some(event),
                None => host
                    .call(&feed.pull, &[])
                    .and_then(|v| match v {
                        Value::Missing => Ok(None),
                        v => Ok(Some(event(v.as_str()?))),
                    })
                    .unwrap_or_else(|e| {
                        eprintln!("events: {}", loggable(&e.to_string()));
                        None
                    }),
            };
            let Some(event) = event else { continue };
            match feed.to.try_send(event) {
                Ok(()) => moved = true,
                Err(TrySendError::Full(event)) => feed.held = Some(event),
                Err(TrySendError::Disconnected(_)) => continue,
            }
            self.feeds.borrow_mut().push(feed);
        }
        moved
    }

    /// Takes no more connections, answers what is in hand, and leaves.
    pub fn stop(&self, host: &mut dyn Host) {
        if self.shared.stopping.swap(true, SeqCst) {
            return;
        }
        // The accepting thread is asleep until someone knocks.
        let _ = TcpStream::connect_timeout(&self.near(), Duration::from_secs(1));
        self.feeds.borrow_mut().clear();
        let deadline = Instant::now() + DRAIN;
        while self.shared.open.load(SeqCst) > 0 && Instant::now() < deadline {
            self.turn(host, Duration::from_millis(10));
        }
        LIVE.with(|l| l.borrow_mut().retain(|s| !std::ptr::eq(&**s, self)));
    }

    /// Serves until the program is told to stop from outside.
    pub fn run(&self, host: &mut dyn Host) -> Result<()> {
        let quit = interrupts()?;
        quit.store(false, SeqCst);
        while !quit.load(SeqCst) && !self.shared.stopping.load(SeqCst) {
            self.turn(host, Duration::from_millis(100));
            let stopped = check_interrupt();
            if stopped.is_err() && !quit.load(SeqCst) {
                quit.store(true, SeqCst);
                self.stop(host);
                return stopped;
            }
        }
        quit.store(true, SeqCst);
        self.stop(host);
        Ok(())
    }
}

/// A flag that ctrl-c raises. While it is already up, the signal does what it
/// does in any other program and ends it.
#[cfg(feature = "native")]
fn interrupts() -> Result<&'static Arc<AtomicBool>> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    static FLAG: OnceLock<std::result::Result<Arc<AtomicBool>, String>> = OnceLock::new();
    let flag = FLAG.get_or_init(|| {
        let flag = Arc::new(AtomicBool::new(true));
        for signal in [SIGINT, SIGTERM] {
            signal_hook::flag::register_conditional_default(signal, flag.clone())
                .and_then(|_| signal_hook::flag::register(signal, flag.clone()))
                .map_err(|e| e.to_string())?;
        }
        Ok(flag)
    });
    flag.as_ref().map_err(|e| Error::new(format!("cannot listen for ctrl-c: {e}"), 0))
}

#[cfg(not(feature = "native"))]
fn interrupts() -> Result<&'static Arc<AtomicBool>> {
    fail("nothing can serve here")
}

/// Runs `work` away from the interpreter while it goes on answering for its
/// own servers, so a program may call a service it is itself providing.
#[cfg(feature = "native")]
pub fn while_serving<T: Send + 'static>(host: &mut dyn Host, work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    let live: Vec<Rc<Server>> = LIVE.with(|l| l.borrow().clone());
    let (done, result) = sync_channel(1);
    std::thread::spawn(move || done.send(work()));
    // Its own servers need answering while it waits. With none there is only
    // an interrupt to look up for.
    let patience = Duration::from_millis(if live.is_empty() { 50 } else { 0 });
    loop {
        for server in &live {
            server.turn(host, Duration::from_millis(1));
        }
        match result.recv_timeout(patience) {
            Ok(out) => return Ok(out),
            Err(RecvTimeoutError::Timeout) => check_interrupt()?,
            Err(RecvTimeoutError::Disconnected) => return fail("the request stopped without an answer"),
        }
    }
}

/// One server-sent event. The data is JSON, which never holds a bare line
/// break, so it is always one line.
pub fn event(data: &str) -> String {
    format!("data: {}\n\n", data.replace(['\r', '\n'], " "))
}

pub fn plain(status: u16, message: &str) -> Answer {
    let body = serde_json::json!({ "error": message }).to_string();
    Answer::Text { status, headers: vec![("content-type".into(), "application/json".into())], body }
}

/// An error may quote a visitor. Shown as it is, a control character could
/// drive the terminal, and a line break could pass for an entry of its own.
fn loggable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out += "\n  ",
            c if c.is_control() => out.extend(c.escape_default()),
            c => out.push(c),
        }
    }
    out
}

fn accept(listener: TcpListener, shared: Arc<Shared>, queue: SyncSender<Job>) {
    for (id, stream) in listener.incoming().enumerate() {
        if shared.stopping.load(SeqCst) {
            return;
        }
        let Ok(stream) = stream else {
            // Out of file handles, most likely, so one has to be let go, and
            // trying again at once only spins.
            shared.shed(&mut shared.visitors());
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let _ = stream.set_write_timeout(Some(WRITE_TIME));
        let _ = stream.set_nodelay(true);
        let stream = Arc::new(stream);
        if !shared.admit(id, &stream) {
            let _ = respond(&stream, &Request::default(), plain(503, "too many connections"), false, &shared);
            continue;
        }
        shared.open.fetch_add(1, SeqCst);
        let (ours, queue) = (Open(shared.clone(), id), queue.clone());
        // A thread that cannot start drops its connection with it.
        let _ = std::thread::Builder::new().spawn(move || converse(stream, &ours, &queue));
    }
}

/// Counts a connection for as long as it lives, however its thread ends.
struct Open(Arc<Shared>, usize);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.visitors().retain(|v| v.id != self.1);
        self.0.open.fetch_sub(1, SeqCst);
    }
}

fn converse(stream: Arc<TcpStream>, Open(shared, id): &Open, queue: &SyncSender<Job>) {
    let mut peer = Peer::new(stream);
    while shared.reached(*id, Stage::Idle) && peer.wait(IDLE, || shared.stopping.load(SeqCst)) {
        if !shared.reached(*id, Stage::Sending) {
            return;
        }
        let request = match peer.request(shared.body_limit) {
            Ok(request) => request,
            Err(Refusal::Gone) => return,
            Err(Refusal::Status(status, why)) => {
                let _ = respond(&peer.stream, &Request::default(), plain(status, why), false, shared);
                return linger(&peer.stream);
            }
        };
        if !shared.reached(*id, Stage::Answered) {
            return;
        }
        if !shared.answers_to(&request) {
            let name = request.header("host").unwrap_or_default();
            eprintln!("refused a request for {}, which is not in names", name.escape_debug());
            let _ = respond(&peer.stream, &request, plain(421, "this server does not answer to that name"), false, shared);
            return linger(&peer.stream);
        }
        let (reply, answer) = sync_channel(1);
        let keep = request.keep_alive;
        let answer = match queue.try_send(Job { request: request.clone(), reply }) {
            Ok(()) => answer.recv().unwrap_or_else(|_| plain(503, "the server is stopping")),
            Err(_) => plain(503, "the server is busy"),
        };
        let keep = keep && !shared.stopping.load(SeqCst) && !matches!(answer, Answer::Events { .. });
        if respond(&peer.stream, &request, answer, keep, shared).is_err() || !keep {
            return;
        }
    }
}

/// Reads off what is still arriving, briefly. Closing on unread bytes resets
/// the connection, and the visitor would never see why it was refused.
fn linger(mut stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut sink = [0u8; 16 * 1024];
    while Instant::now() < deadline && matches!(io::Read::read(&mut stream, &mut sink), Ok(n) if n > 0) {}
}

/// A visitor who reads a byte now and then never lets one write time out, so
/// an answer as a whole has a pace to keep up.
struct Paced<W> {
    to: W,
    began: Option<Instant>,
    sent: u64,
}

/// Bytes a second, which a poor phone connection still beats.
const PACE: u64 = 1024;

impl<W: Write> Paced<W> {
    fn new(to: W, paced: bool) -> Self {
        Paced { to, began: paced.then(Instant::now), sent: 0 }
    }
}

impl<W: Write> Write for Paced<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let allowed = WRITE_TIME + Duration::from_secs(self.sent / PACE);
        if self.began.is_some_and(|began| began.elapsed() > allowed) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = self.to.write(bytes)?;
        self.sent += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

fn respond(stream: &TcpStream, request: &Request, answer: Answer, keep: bool, shared: &Shared) -> io::Result<()> {
    let mut to = BufWriter::new(Paced::new(stream, !matches!(answer, Answer::Events { .. })));
    let bodiless = request.method == "HEAD";
    match answer {
        Answer::Text { status, headers, body } => {
            let never = status < 200 || status == 204 || status == 304;
            let length = if never { Length::None } else { Length::Known(body.len() as u64) };
            write_head(&mut to, status, &headers, length, keep)?;
            if !bodiless && !never {
                to.write_all(body.as_bytes())?;
            }
        }
        Answer::File { status, headers, path } => files::send(&mut to, request, &path, status, headers, keep)?,
        Answer::Events { status, headers, from, here: _here } => {
            write_head(&mut to, status, &headers, Length::Chunked, false)?;
            to.flush()?;
            if !bodiless {
                stream_events(&mut to, &from, shared)?;
            }
        }
    }
    to.flush()
}

fn stream_events(to: &mut impl Write, from: &Receiver<String>, shared: &Shared) -> io::Result<()> {
    let mut quiet = Instant::now();
    while !shared.stopping.load(SeqCst) {
        match from.recv_timeout(Duration::from_millis(250)) {
            Ok(event) => write_chunk(to, event.as_bytes())?,
            // A remark is the only way to learn that a silent listener left.
            Err(RecvTimeoutError::Timeout) if quiet.elapsed() >= HEARTBEAT => write_chunk(to, b": \n\n")?,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        }
        to.flush()?;
        quiet = Instant::now();
    }
    to.write_all(b"0\r\n\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_read_too_slowly_is_given_up() {
        let minute = Instant::now().checked_sub(Duration::from_secs(60));
        let mut slow = Paced { to: Vec::new(), began: minute, sent: 20 * PACE };
        assert_eq!(slow.write(b"x").unwrap_err().kind(), io::ErrorKind::TimedOut);
        let mut steady = Paced { to: Vec::new(), began: minute, sent: 40 * PACE };
        assert!(steady.write(b"x").is_ok());
        let mut events = Paced { to: Vec::new(), began: None, sent: 0 };
        assert!(events.write(b"x").is_ok());
    }

    #[test]
    fn a_visitor_cannot_write_the_log() {
        assert_eq!(loggable("no \u{1b}[2Jname\nGET /: ok\r"), "no \\u{1b}[2Jname\n  GET /: ok\\r");
    }
}
