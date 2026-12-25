//! openpi's wire format: msgpack over a websocket, with a NumPy array written
//! as a map of its bytes, dtype and shape.
//!
//! The websocket frames are made here and not in `web`, because two camera
//! images are 300,000 bytes, and masking those one at a time in monty takes
//! longer than the policy does.

use crate::wire::{entries, fail, json, json_num, record};
use monty_vm::native::Host;
use monty_vm::value::Json;
use monty_vm::{pixels, Cut, Error, Pixels, Result, Socket, Value};
use rmpv::Value as Pack;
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
    if let Some(p) = pixels(v) {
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

fn send(s: &Socket, opcode: u8, payload: &[u8], until: Instant) -> Talk<()> {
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
fn message(s: &Socket, until: Instant) -> Talk<(u8, Vec<u8>)> {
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

/// Gives up on this connection. A reply still on its way would otherwise be
/// read as the answer to the next observation.
fn drop_it<T>(s: &Socket, message: String) -> Result<T> {
    s.close();
    fail(message)
}

/// The result of talking, or None when the time ran out.
fn settle<T>(s: &Socket, talk: Talk<T>) -> Result<Option<T>> {
    match talk {
        Ok(v) => Ok(Some(v)),
        Err(cut) => {
            s.close();
            match cut {
                Cut::Late => Ok(None),
                Cut::Closed => fail(format!("lost {}: it closed the connection", s.label())),
                Cut::Lost(why) => fail(format!("lost {}: {why}", s.label())),
                Cut::Stopped(e) => Err(e),
            }
        }
    }
}

/// The next answer, or None with the connection given up on.
fn reply(s: &Socket, until: Instant) -> Result<Option<Vec<u8>>> {
    let Some((kind, data)) = settle(s, message(s, until))? else { return Ok(None) };
    match kind {
        CLOSE => {
            let why = text(data.get(2..).unwrap_or_default());
            drop_it(s, format!("{} closed the connection: {why}", s.label()))
        }
        // The server sends a traceback as text, and then hangs up.
        TEXT => {
            let said = text(&data);
            drop_it(s, format!("the policy failed: {}", said.trim().lines().last().unwrap_or("no reason given")))
        }
        _ => Ok(Some(data)),
    }
}

// ---- the natives -----------------------------------------------------

fn seconds(v: &Value) -> Result<Duration> {
    Ok(Duration::from_secs_f64(v.as_num()?.clamp(0.0, 1e9)))
}

pub fn greeting(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let s: &Socket = a[0].downcast()?;
    match reply(s, Instant::now() + seconds(&a[1])?)? {
        Some(data) => Ok(json(Got::Map(read(&data, &s.label())?).json())),
        None => Err(Error::new(format!("{} did not introduce itself", s.label()), 0)
            .hint("is it an openpi policy server?")),
    }
}

/// Whether the server is still there, after answering the pings that arrived
/// since the last call. A server hangs up on a client that leaves them
/// unanswered.
pub fn alive(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let s: &Socket = a[0].downcast()?;
    let up = s.is_open() && matches!(catch_up(s), Ok(true));
    if !up {
        s.close();
    }
    Ok(Value::Bool(up))
}

fn catch_up(s: &Socket) -> Talk<bool> {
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

pub fn infer(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let s: &Socket = a[0].downcast()?;
    let seen = plain(&a[1]);
    if !matches!(seen, Value::Record(_) | Value::Map(_) | Value::Json(_)) {
        return Err(Error::new("an observation is a record", 0).hint("{state: [0, 1], prompt: \"lift\"}"));
    }
    let joints: Vec<String> =
        a[2].to_values()?.iter().map(|j| Ok(j.as_str()?.to_string())).collect::<Result<_>>()?;
    let mut payload = vec![];
    rmpv::encode::write_value(&mut payload, &outgoing(&seen, "the observation", a[3].as_bool()?)?)
        .map_err(|e| Error::new(format!("cannot pack the observation: {e}"), 0))?;
    let start = Instant::now();
    let until = start + seconds(&a[4])?;
    if settle(s, send(s, BINARY, &payload, until))?.is_none() {
        return Ok(Value::Missing);
    }
    let Some(data) = reply(s, until)? else { return Ok(Value::Missing) };
    let took = start.elapsed().as_secs_f64();
    let mut parts = read(&data, &s.label())?;
    let names = parts.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(", ");
    let actions = parts.iter().position(|(k, _)| k == "actions").map(|i| parts.remove(i).1);
    let steps = chunk(actions, &names, &joints)?;
    Ok(record([("rest", json(Got::Map(parts).json())), ("steps", json(steps)), ("took", Value::Num(took))]))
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
