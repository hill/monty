//! openpi's wire format: msgpack over a websocket, with a NumPy array written
//! as a map of its bytes, dtype and shape.
//!
//! The websocket frames are made here and not in `web`, because two camera
//! images are 300,000 bytes, and masking those one at a time in monty takes
//! longer than the policy does.

use crate::wire::{entries, fail, field, json, json_num, record, text_field};
use monty_vm::native::Host;
use base64::prelude::{Engine, BASE64_STANDARD};
use monty_vm::value::{Json, Object};
use monty_vm::{check_interrupt, pixels, Cut, Error, Pixels, Result, Socket, Value, Wire};
use rmpv::Value as Pack;
use sha1::{Digest, Sha1};
use std::any::Any;
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

// ---- what goes out ---------------------------------------------------

fn array(data: Vec<u8>, dtype: &str, shape: &[usize]) -> Pack {
    let key = |name: &str| Pack::Binary(name.as_bytes().to_vec());
    Pack::Map(vec![
        (key("__ndarray__"), Pack::Boolean(true)),
        (key("data"), Pack::Binary(data)),
        (key("dtype"), dtype.into()),
        (key("shape"), Pack::Array(shape.iter().map(|n| Pack::from(*n as u64)).collect())),
    ])
}

fn image(p: &Pixels, channels_first: bool) -> Pack {
    if channels_first {
        let data = (0..3).flat_map(|c| p.rgba.iter().map(move |x| x[c])).collect();
        return array(data, "|u1", &[3, p.height, p.width]);
    }
    array(p.rgba.iter().flat_map(|x| [x[0], x[1], x[2]]).collect(), "|u1", &[p.height, p.width, 3])
}

fn doubles(values: &[f64], shape: &[usize], name: &str) -> Result<Pack> {
    if values.iter().any(|n| !n.is_finite()) {
        return fail(format!("{name} holds a number that is not finite"));
    }
    Ok(array(values.iter().flat_map(|n| n.to_le_bytes()).collect(), "<f8", shape))
}

/// JSON with its lists and numbers as the values a program would have written.
fn plain(v: &Value) -> Value {
    fn of(j: &Json) -> Value {
        match j {
            Json::Null => Value::Missing,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => Value::Num(n.as_f64().unwrap_or(f64::NAN)),
            Json::String(s) => Value::str(s.as_str()),
            Json::Array(items) => Value::list(items.iter().map(of).collect()),
            Json::Object(_) => json(j.clone()),
        }
    }
    match v {
        Value::Json(j) => of(j),
        v => v.clone(),
    }
}

fn is_row(v: &Value) -> bool {
    matches!(v, Value::List(_) | Value::Col(_))
}

/// A list of numbers, or a list of equally long ones, as doubles.
fn numbers(v: &Value, name: &str) -> Result<Pack> {
    let flat = |v: &Value| v.to_nums().map_err(|_| Error::new(format!("{name} holds something that is not a number"), 0));
    let rows = match v {
        Value::List(l) => l.borrow().to_values(),
        _ => vec![],
    };
    if !rows.first().is_some_and(is_row) {
        let values = flat(v)?;
        return doubles(&values, &[values.len()], name);
    }
    let uneven = || Error::new(format!("the rows of {name} are not all as long as each other"), 0);
    let mut values = vec![];
    let mut wide = None;
    for row in &rows {
        if !is_row(row) {
            return Err(uneven());
        }
        let row = flat(row)?;
        if *wide.get_or_insert(row.len()) != row.len() {
            return Err(uneven());
        }
        values.extend(row);
    }
    doubles(&values, &[rows.len(), wide.unwrap_or(0)], name)
}

fn outgoing(v: &Value, name: &str, channels_first: bool) -> Result<Pack> {
    let v = &plain(v);
    if let Some(p) = pixels(v)? {
        return Ok(image(&p, channels_first));
    }
    match v {
        Value::Record(_) | Value::Map(_) | Value::Json(_) => {
            let parts = entries(v)?.into_iter().map(|(k, v)| Ok((k.as_str().into(), outgoing(&v, &k, channels_first)?)));
            Ok(Pack::Map(parts.collect::<Result<_>>()?))
        }
        Value::List(_) | Value::Col(_) => numbers(v, name),
        Value::Num(n) => doubles(&[*n], &[], name),
        Value::Str(s) => Ok(s.as_str().into()),
        Value::Bool(b) => Ok(Pack::Boolean(*b)),
        Value::Missing | Value::Nil => fail(format!("{name} is missing from the observation")),
        _ => Err(Error::new(format!("{name} cannot go in an observation"), 0)
            .hint("images, numbers, lists of numbers and text can")),
    }
}

// ---- what comes back -------------------------------------------------

/// A message with its arrays unpacked. JSON cannot hold a number that is not
/// finite, and one of those in an action has to be noticed.
#[derive(Debug)]
enum Got {
    Nothing,
    Bool(bool),
    Num(f64),
    Text(String),
    List(Vec<Got>),
    Map(Vec<(String, Got)>),
}

impl Got {
    /// A number that is not finite is null here.
    fn json(self) -> Json {
        match self {
            Got::Nothing => Json::Null,
            Got::Bool(b) => Json::Bool(b),
            Got::Num(n) => json_num(n).unwrap_or(Json::Null),
            Got::Text(s) => Json::String(s),
            Got::List(items) => Json::Array(items.into_iter().map(Got::json).collect()),
            Got::Map(parts) => Json::Object(parts.into_iter().map(|(k, v)| (k, v.json())).collect()),
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn key(v: &Pack) -> String {
    match v {
        Pack::String(s) => text(s.as_bytes()),
        Pack::Binary(b) => text(b),
        v => v.to_string(),
    }
}

type Read<T> = std::result::Result<T, String>;

fn incoming(v: Pack) -> Read<Got> {
    Ok(match v {
        Pack::Nil => Got::Nothing,
        Pack::Boolean(b) => Got::Bool(b),
        Pack::Integer(n) => Got::Num(n.as_f64().unwrap_or(f64::NAN)),
        Pack::F32(n) => Got::Num(n.into()),
        Pack::F64(n) => Got::Num(n),
        Pack::String(s) => Got::Text(text(s.as_bytes())),
        Pack::Binary(b) => Got::Text(text(&b)),
        Pack::Array(items) => Got::List(items.into_iter().map(incoming).collect::<Read<_>>()?),
        Pack::Map(mut parts) => {
            let marked = |name: &str| parts.iter().any(|(k, _)| matches!(k, Pack::Binary(b) if b == name.as_bytes()));
            let (whole, single) = (marked("__ndarray__"), marked("__npgeneric__"));
            let mut part = |name: &str| {
                let at = parts.iter().position(|(k, _)| key(k) == name);
                at.map(|i| parts.swap_remove(i).1).ok_or_else(|| format!("an array has no {name}"))
            };
            if single {
                return incoming(part("data")?);
            }
            if whole {
                return unpack(&part("data")?, &part("dtype")?, &part("shape")?);
            }
            Got::Map(parts.into_iter().map(|(k, v)| Ok((key(&k), incoming(v)?))).collect::<Read<_>>()?)
        }
        Pack::Ext(..) => return Err("an extension type".into()),
    })
}

/// An IEEE half, which is what a policy run in low precision answers with.
fn half(bits: u16) -> f64 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let (power, part) = (i32::from(bits >> 10 & 31), f64::from(bits & 1023));
    sign * match power {
        0 => part * 2f64.powi(-24),
        31 if part == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + part / 1024.0) * 2f64.powi(power - 15),
    }
}

fn unpack(data: &Pack, dtype: &Pack, shape: &Pack) -> Read<Got> {
    let (Pack::Binary(data), Some(dtype), Some(shape)) = (data, dtype.as_str(), shape.as_array()) else {
        return Err("an array without bytes, a dtype and a shape".into());
    };
    let shape: Vec<usize> =
        shape.iter().map(|n| n.as_u64().map(|n| n as usize)).collect::<Option<_>>().ok_or("a shape that is not whole")?;
    let big = dtype.starts_with('>');
    macro_rules! each {
        ($t:ty, $n:literal, $to:expr) => {{
            let whole = data.chunks_exact($n);
            if !whole.remainder().is_empty() {
                return Err(format!("{} bytes of {dtype}", data.len()));
            }
            whole
                .map(|c| {
                    let mut bytes = [0u8; $n];
                    bytes.copy_from_slice(c);
                    $to(if big { <$t>::from_be_bytes(bytes) } else { <$t>::from_le_bytes(bytes) })
                })
                .collect::<Vec<Got>>()
        }};
    }
    let flat = match dtype.get(1..).unwrap_or_default() {
        "f2" => each!(u16, 2, |n| Got::Num(half(n))),
        "f4" => each!(f32, 4, |n| Got::Num(f64::from(n))),
        "f8" => each!(f64, 8, Got::Num),
        "u1" => each!(u8, 1, |n| Got::Num(f64::from(n))),
        "i1" => each!(i8, 1, |n| Got::Num(f64::from(n))),
        "b1" => each!(u8, 1, |n| Got::Bool(n != 0)),
        "i4" => each!(i32, 4, |n| Got::Num(f64::from(n))),
        "u4" => each!(u32, 4, |n| Got::Num(f64::from(n))),
        "i8" => each!(i64, 8, |n| Got::Num(n as f64)),
        "u8" => each!(u64, 8, |n| Got::Num(n as f64)),
        _ => return Err(format!("an array of {dtype}, which has no reader here")),
    };
    if shape.iter().try_fold(1usize, |all, n| all.checked_mul(*n)) != Some(flat.len()) {
        return Err(format!("{} numbers for a shape of {shape:?}", flat.len()));
    }
    let mut flat = flat;
    if shape.is_empty() {
        return Ok(flat.remove(0));
    }
    for wide in shape[1..].iter().rev() {
        let mut left = flat.into_iter();
        let mut rows = vec![];
        while *wide > 0 && left.len() > 0 {
            rows.push(Got::List(left.by_ref().take(*wide).collect()));
        }
        flat = rows;
    }
    Ok(Got::List(flat))
}

/// The named parts of a message.
fn read(data: &[u8], label: &str) -> Result<Vec<(String, Got)>> {
    let mut rest = data;
    let found = rmpv::decode::read_value(&mut rest).map_err(|e| e.to_string());
    match found.and_then(incoming) {
        Ok(Got::Map(parts)) if rest.is_empty() => Ok(parts),
        Ok(_) => fail(format!("{label} sent a message that is not openpi's")),
        Err(e) => fail(format!("{label} sent a message that is not openpi's: {e}")),
    }
}

// ---- websocket frames ------------------------------------------------

type Talk<T> = std::result::Result<T, Cut>;

fn send(s: &mut Wire, opcode: u8, payload: &[u8], until: Instant) -> Talk<()> {
    let size = payload.len();
    let mut frame = Vec::with_capacity(size + 14);
    frame.push(128 | opcode);
    match size {
        0..126 => frame.push(128 | size as u8),
        126..65536 => {
            frame.push(254);
            frame.extend((size as u16).to_be_bytes());
        }
        _ => {
            frame.push(255);
            frame.extend((size as u64).to_be_bytes());
        }
    }
    let mut mask = [0; 4];
    getrandom::fill(&mut mask).map_err(|e| Cut::Lost(e.to_string()))?;
    frame.extend(mask);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.send_by(&frame, until)
}

/// The next whole message. Pings are answered on the way.
fn message(s: &mut Wire, until: Instant) -> Talk<(u8, Vec<u8>)> {
    let (mut kind, mut whole) = (0, vec![]);
    loop {
        let head = s.take_by(2, until)?;
        let size = match head[1] & 127 {
            n @ 0..126 => usize::from(n),
            n => {
                let bytes = s.take_by(if n == 126 { 2 } else { 8 }, until)?;
                bytes.iter().fold(0, |all, b| all << 8 | usize::from(*b))
            }
        };
        let payload = s.take_by(size, until)?;
        match head[0] & 15 {
            PING => send(s, PONG, &payload, until)?,
            PONG => {}
            CLOSE => return Ok((CLOSE, payload)),
            opcode => {
                kind = if kind == 0 { opcode } else { kind };
                whole.extend(payload);
                if head[0] & 128 != 0 {
                    return Ok((kind, whole));
                }
            }
        }
    }
}

/// Why there is no answer. Running out of time is no fault of the program's.
enum Miss {
    Late,
    Failed(Error),
}

impl From<Error> for Miss {
    fn from(e: Error) -> Miss {
        Miss::Failed(e)
    }
}

type Tried<T> = std::result::Result<T, Miss>;

fn miss<T>(message: String) -> Tried<T> {
    Err(Miss::Failed(Error::new(message, 0)))
}

/// What a break in the conversation means for the question being asked.
fn lost(cut: Cut, whom: &str) -> Miss {
    match cut {
        Cut::Late => Miss::Late,
        Cut::Closed => Miss::Failed(Error::new(format!("lost {whom}: it closed the connection"), 0)),
        Cut::Lost(why) => Miss::Failed(Error::new(format!("lost {whom}: {why}"), 0)),
        Cut::Stopped(e) => Miss::Failed(e),
    }
}

fn reply(s: &mut Wire, until: Instant) -> Tried<Vec<u8>> {
    let (kind, data) = message(s, until).map_err(|cut| lost(cut, s.label()))?;
    match kind {
        CLOSE => {
            let why = text(data.get(2..).unwrap_or_default());
            miss(format!("{} closed the connection: {why}", s.label()))
        }
        // The server sends a traceback as text, and then hangs up.
        TEXT => {
            let said = text(&data);
            miss(format!("the policy failed: {}", said.trim().lines().last().unwrap_or("no reason given")))
        }
        _ => Ok(data),
    }
}

// ---- opening a conversation ------------------------------------------

struct Address<'a> {
    secret: bool,
    /// The host and port as the url writes them.
    place: &'a str,
    host: &'a str,
    port: u16,
    path: String,
}

fn address(url: &str) -> Option<Address<'_>> {
    let (secret, rest) = match url.split_once("://")? {
        ("ws", rest) => (false, rest),
        ("wss", rest) => (true, rest),
        _ => return None,
    };
    if url.contains(|c: char| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let rest = rest.split('#').next()?;
    let (place, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (host, port) = match place.strip_prefix('[') {
        Some(v6) => v6.split_once(']').map(|(host, port)| (host, port.strip_prefix(':')))?,
        None => place.split_once(':').map_or((place, None), |(host, port)| (host, Some(port))),
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None => if secret { 443 } else { 80 },
    };
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    (!host.is_empty() && !host.contains('@')).then_some(Address { secret, place, host, port, path })
}

/// A websocket to a policy server, and what the server says first. A server
/// that is still thinking accepts the connection and says nothing, so that is
/// late and not a failure.
fn dial(url: &str, key: &str, until: Instant, line: &Line) -> Tried<(Wire, Json)> {
    let Some(at) = address(url) else { return miss(format!("{url} is not a ws:// or wss:// address")) };
    if key.contains(char::is_control) {
        return miss("a key cannot hold a line break".into());
    }
    let mut s = Wire::open(at.host, at.port, at.secret, until).map_err(|cut| match cut {
        Cut::Lost(why) => Miss::Failed(Error::new(why, 0)),
        cut => lost(cut, url),
    })?;
    line.hold(&s);
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(|e| Error::new(format!("no random bytes: {e}"), 0))?;
    let nonce = BASE64_STANDARD.encode(nonce);
    let mut head = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n",
        at.path, at.place
    );
    if !key.is_empty() {
        head += &format!("Authorization: Api-Key {key}\r\n");
    }
    head += "\r\n";
    s.send_by(head.as_bytes(), until).map_err(|cut| lost(cut, url))?;
    let mut given = vec![];
    while !given.ends_with(b"\r\n\r\n") {
        given.extend(s.take_by(1, until).map_err(|cut| lost(cut, url))?);
        if given.len() > 65536 {
            return miss(format!("{url} did not answer the websocket handshake"));
        }
    }
    let given = text(&given);
    let mut lines = given.lines();
    let status = lines.next().unwrap_or_default();
    if status.split(' ').nth(1) != Some("101") {
        return miss(format!("{url} refused the websocket with {status}"));
    }
    let accept = BASE64_STANDARD.encode(Sha1::digest(format!("{nonce}258EAFA5-E914-47DA-95CA-C5AB0DC85B11")));
    let mut fields = lines.filter_map(|l| l.split_once(':'));
    if !fields.any(|(k, v)| k.trim().eq_ignore_ascii_case("sec-websocket-accept") && v.trim() == accept) {
        return miss(format!("{url} answered the websocket handshake with the wrong key"));
    }
    let data = reply(&mut s, until)?;
    let about = Got::Map(read(&data, s.label())?).json();
    Ok((s, about))
}

/// Whether the server is still there, after answering the pings that arrived
/// since the last call. A server hangs up on a client that leaves them
/// unanswered.
fn alive(s: &mut Wire) -> Talk<bool> {
    let until = Instant::now() + Duration::from_secs(1);
    while let [first, ..] = s.peek(1)?[..] {
        if !matches!(first & 15, PING | PONG) {
            return Ok(false);
        }
        // A control frame's length always fits in its second byte.
        let size = usize::from(s.take_by(2, until)?[1] & 127);
        let payload = s.take_by(size, until)?;
        if first & 15 == PING {
            send(s, PONG, &payload, until)?;
        }
    }
    Ok(true)
}

// ---- one question ----------------------------------------------------

/// What an exchange needs, with nothing in it that belongs to the program, so
/// it can go to another thread.
struct Question {
    url: String,
    key: String,
    joints: Vec<String>,
    payload: Vec<u8>,
    limit: Duration,
}

struct Answer {
    steps: Json,
    rest: Json,
    took: f64,
}

impl Question {
    fn new(policy: &Value, seen: &Value, limit: &Value) -> Result<Question> {
        let seen = plain(seen);
        if !matches!(seen, Value::Record(_) | Value::Map(_) | Value::Json(_)) {
            return Err(Error::new("an observation is a record", 0).hint("{state: [0, 1], prompt: \"lift\"}"));
        }
        let first = field(policy, "channels_first")?.as_bool()?;
        let mut payload = vec![];
        rmpv::encode::write_value(&mut payload, &outgoing(&seen, "the observation", first)?)
            .map_err(|e| Error::new(format!("cannot pack the observation: {e}"), 0))?;
        let joints = field(policy, "joints")?.to_values()?;
        Ok(Question {
            url: text_field(policy, "url")?,
            key: text_field(policy, "key")?,
            joints: joints.iter().map(|j| Ok(j.as_str()?.to_string())).collect::<Result<_>>()?,
            payload,
            limit: seconds(limit)?,
        })
    }

    /// Asks over `wire`, or over a new one when the server has gone. A wire
    /// that did not carry a whole answer is closed. A reply still on its way
    /// would otherwise be read as the answer to the next question.
    fn ask(&self, wire: &mut Wire, line: &Line) -> Tried<Answer> {
        let out = self.exchange(wire, line);
        if out.is_err() {
            wire.close();
        }
        out
    }

    fn exchange(&self, wire: &mut Wire, line: &Line) -> Tried<Answer> {
        let start = Instant::now();
        let until = start + self.limit;
        line.hold(wire);
        if !wire.is_open() || !alive(wire).unwrap_or(false) {
            wire.close();
            *wire = dial(&self.url, &self.key, until, line)?.0;
        }
        send(wire, BINARY, &self.payload, until).map_err(|cut| lost(cut, wire.label()))?;
        let data = reply(wire, until)?;
        let took = start.elapsed().as_secs_f64();
        let mut parts = read(&data, wire.label())?;
        let names = parts.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(", ");
        let actions = parts.iter().position(|(k, _)| k == "actions").map(|i| parts.remove(i).1);
        Ok(Answer { steps: chunk(actions, &names, &self.joints)?, rest: Got::Map(parts).json(), took })
    }
}

/// The actions as a column for each joint.
fn chunk(actions: Option<Got>, names: &str, joints: &[String]) -> Result<Json> {
    let none = || Error::new("the policy gave no chunk of actions", 0).hint(format!("it gave {names}"));
    let Some(Got::List(steps)) = actions else { return Err(none()) };
    let mut columns = vec![Vec::with_capacity(steps.len()); joints.len()];
    for (i, step) in steps.into_iter().enumerate() {
        let Got::List(step) = step else { return Err(none()) };
        if step.len() != joints.len() {
            return fail(format!("the policy gives {} actions a step, and joints names {}", step.len(), joints.len()));
        }
        for ((value, joint), column) in step.into_iter().zip(joints).zip(&mut columns) {
            match value {
                Got::Num(n) if n.is_finite() => column.push(json_num(n)?),
                Got::Num(n) => return fail(format!("the policy gave {} for {joint} at step {i}", n.to_string().to_lowercase())),
                _ => return fail(format!("the policy gave something that is not a number for {joint} at step {i}")),
            }
        }
    }
    Ok(Json::Object(joints.iter().cloned().zip(columns.into_iter().map(Json::Array)).collect()))
}

// ---- a question on a thread of its own -------------------------------

/// Lets one thread hang up on a conversation that another is waiting on.
#[derive(Default)]
struct Line(Mutex<(bool, Option<TcpStream>)>);

impl Line {
    fn hold(&self, wire: &Wire) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.1 = wire.handle();
        if held.0 {
            hang_up(&held.1);
        }
    }

    /// Lets go, once the conversation is back with the program.
    fn release(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1 = None;
    }

    fn cut(&self) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.0 = true;
        hang_up(&held.1);
    }
}

fn hang_up(line: &Option<TcpStream>) {
    if let Some(tcp) = line {
        // The far end may have gone already.
        let _ = tcp.shutdown(Shutdown::Both);
    }
}

struct Call {
    /// The policy's socket, which gets the conversation back.
    socket: Value,
    line: Arc<Line>,
    done: Receiver<(Wire, Tried<Answer>)>,
}

impl Drop for Call {
    fn drop(&mut self) {
        self.line.cut();
    }
}

impl Object for Call {
    fn type_name(&self) -> &str {
        "_Call"
    }

    fn present(&self) -> String {
        "<question>".into()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

// ---- the natives -----------------------------------------------------

fn seconds(v: &Value) -> Result<Duration> {
    Ok(Duration::from_secs_f64(v.as_num()?.clamp(0.0, 1e9)))
}

pub fn open(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let url = a[0].as_str()?;
    match dial(url, a[1].as_str()?, Instant::now() + seconds(&a[2])?, &Line::default()) {
        Ok((wire, about)) => Ok(record([("about", json(about)), ("socket", Socket::new(wire))])),
        Err(Miss::Late) => {
            Err(Error::new(format!("{url} did not introduce itself"), 0).hint("is it an openpi policy server?"))
        }
        Err(Miss::Failed(e)) => Err(e),
    }
}

pub fn infer(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let question = Question::new(&a[0], &a[1], &a[2])?;
    let socket = field(&a[0], "socket")?;
    let socket: &Socket = socket.downcast()?;
    let mut wire = socket.take();
    let answer = question.ask(&mut wire, &Line::default());
    socket.put(wire);
    match answer {
        Ok(got) => Ok(record([("rest", json(got.rest)), ("steps", json(got.steps)), ("took", Value::Num(got.took))])),
        Err(Miss::Late) => Ok(Value::Missing),
        Err(Miss::Failed(e)) => Err(e),
    }
}

pub fn start(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let question = Question::new(&a[0], &a[1], &a[2])?;
    let socket = field(&a[0], "socket")?;
    let mut wire = socket.downcast::<Socket>()?.take();
    let line = Arc::new(Line::default());
    let (to, done) = sync_channel(1);
    let theirs = line.clone();
    std::thread::Builder::new()
        .spawn(move || {
            let answer = question.ask(&mut wire, &theirs);
            // Nobody is waiting when the loop has ended.
            let _ = to.send((wire, answer));
        })
        .map_err(|e| Error::new(format!("cannot start a thread to ask on: {e}"), 0))?;
    Ok(Value::object(Call { socket, line, done }))
}

/// The answer once there is one. A failure is given as text, because the loop
/// has to hold the robot before it stops.
pub fn poll(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let call: &Call = a[0].downcast()?;
    let answer = match call.done.try_recv() {
        Ok((wire, answer)) => {
            call.line.release();
            call.socket.downcast::<Socket>()?.put(wire);
            answer
        }
        Err(TryRecvError::Empty) => return Ok(Value::Missing),
        Err(TryRecvError::Disconnected) => miss("the question was lost".into()),
    };
    let (failed, late, steps, took) = match answer {
        Ok(got) => (String::new(), false, got.steps, got.took),
        Err(Miss::Late) => (String::new(), true, Json::Object(Default::default()), 0.0),
        Err(Miss::Failed(e)) => (e.message, false, Json::Object(Default::default()), 0.0),
    };
    Ok(record([
        ("failed", Value::str(failed)),
        ("late", Value::Bool(late)),
        ("steps", json(steps)),
        ("took", Value::Num(took)),
    ]))
}

/// Seconds since some moment, by a clock that nobody sets.
fn elapsed() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub fn now(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    Ok(Value::Num(elapsed()))
}

pub fn wait(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let until = a[0].as_num()?;
    loop {
        check_interrupt()?;
        let left = until - elapsed();
        if left <= 0.0 {
            return Ok(Value::Nil);
        }
        std::thread::sleep(Duration::from_secs_f64(left.min(0.05)));
    }
}
