//! HTTP, from the socket to the page.

#[cfg(feature = "native")]
mod client;
pub mod files;
mod html;
pub mod message;
mod route;
mod server;

use crate::wire::{fail, field, json, record, text_field, to_json, Base, Kind};
use message::{decode, encode, header_fits, pairs, Pairs, Request};
use monty_vm::native::{Host, Package};
use monty_vm::value::{Json, Object};
use monty_vm::{Error, Result, Value};
use server::{Answer, Handle, Server, BACKLOG};
use std::any::Any;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Weak};

pub static PACKAGE: Package = Package {
    name: "http",
    source: include_str!("../../packages/http.mt"),
    through: &[],
    natives: &[
        ("header", header),
        ("param", param),
        ("query", query),
        ("cookie", cookie),
        ("form", form),
        ("cross_site", cross_site),
        ("input", input),
        ("with_header", with_header),
        ("with_cookie", with_cookie),
        ("_find", find),
        ("_file", file),
        ("_feed", feed),
        ("room", room),
        ("publish", publish),
        ("_subscribe", subscribe),
        ("serve", serve),
        ("start", start),
        ("run", run),
        ("stop", stop),
        ("url", url),
        ("el", html::el),
        ("escape", html::escape),
        ("raw", html::raw),
        ("markup", html::markup),
        ("_document", html::document),
        ("_pairs", parse_pairs),
        ("encode", encode_value),
        ("search", search),
        #[cfg(feature = "native")]
        ("_send", client::send),
        #[cfg(feature = "native")]
        ("call", client::call),
        #[cfg(feature = "native")]
        ("_open", client::open),
        #[cfg(feature = "native")]
        ("_line", client::line),
        #[cfg(feature = "native")]
        ("_event", client::event),
        #[cfg(feature = "native")]
        ("download", client::download),
    ],
};

fn pairs_value(all: &[(String, String)]) -> Value {
    Value::list(
        all.iter().map(|(n, v)| record([("name", Value::str(n.as_str())), ("value", Value::str(v.as_str()))])).collect(),
    )
}

fn pairs_of(value: &Value) -> Result<Pairs> {
    value.to_values()?.iter().map(|p| Ok((text_field(p, "name")?, text_field(p, "value")?))).collect()
}

fn request_value(r: &Request) -> Value {
    record([
        ("body", Value::str(r.body.as_str())),
        ("headers", pairs_value(&r.headers)),
        ("method", Value::str(r.method.as_str())),
        ("params", Value::list(vec![])),
        ("path", Value::str(r.path.as_str())),
        ("query", pairs_value(&r.query)),
    ])
}

fn response_value(status: u16, headers: &[(String, String)], body: &str) -> Value {
    record([
        ("body", Value::str(body)),
        ("headers", pairs_value(headers)),
        ("source", Value::Missing),
        ("status", Value::Num(status.into())),
    ])
}

/// Where a body comes from when it is not text.
enum Source {
    File(PathBuf),
    /// A function that gives the next event as JSON text, then missing.
    Feed(Value),
    /// A room, and the event that greets whoever joins it.
    Room(Value, Option<String>),
}

impl Object for Source {
    fn type_name(&self) -> &str {
        "Source"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

type Pull = Option<(Value, SyncSender<String>)>;

/// A response as the writing thread needs it. An event stream leaves behind
/// the function its events are pulled from.
fn answer_of(response: &Value) -> Result<(Answer, Pull)> {
    let status = field(response, "status")?.as_count("a status")?;
    if !(200..600).contains(&status) {
        return fail(format!("{status} is not a status a response can have"));
    }
    let status = status as u16;
    let headers = pairs_of(&field(response, "headers")?)?;
    headers.iter().try_for_each(|(n, v)| check_header(n, v))?;
    let source = field(response, "source")?;
    if matches!(source, Value::Missing) {
        return Ok((Answer::Text { status, headers, body: text_field(response, "body")? }, None));
    }
    Ok(match source.downcast::<Source>()? {
        Source::File(path) => (Answer::File { status, headers, path: path.clone() }, None),
        Source::Feed(pull) => {
            let (to, from) = sync_channel(BACKLOG);
            (Answer::Events { status, headers, from, here: Arc::default() }, Some((pull.clone(), to)))
        }
        Source::Room(room, first) => {
            let (to, from) = sync_channel(BACKLOG);
            if let Some(event) = first {
                // The channel is new and has room, so this cannot fail.
                let _ = to.try_send(event.clone());
            }
            let here = Arc::default();
            let mut listeners = room.downcast::<Room>()?.0.borrow_mut();
            // A room nobody speaks in would otherwise hold everyone who has
            // ever looked in.
            listeners.retain(|l| l.here.strong_count() > 0);
            listeners.push(Listener { to, here: Arc::downgrade(&here) });
            (Answer::Events { status, headers, from, here }, None)
        }
    })
}

fn check_header(name: &str, value: &str) -> Result<()> {
    if !header_fits(name, value) {
        return fail(format!("the header '{}' would break the response", name.escape_debug()));
    }
    if ["content-length", "transfer-encoding", "connection"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
        return fail(format!("the server writes {name} itself"));
    }
    Ok(())
}

// ── reading a message ──────────────────────────────────────────────────

fn lookup(message: &Value, part: &str, name: &str) -> Result<Option<String>> {
    Ok(pairs_of(&field(message, part)?)?.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v))
}

fn text_or_missing(found: Option<String>) -> Value {
    Value::opt(found.map(Value::str))
}

fn header(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    lookup(&args[0], "headers", args[1].as_str()?).map(text_or_missing)
}

fn first(all: Pairs, name: &str) -> Value {
    text_or_missing(all.into_iter().find(|(n, _)| n == name).map(|(_, v)| v))
}

fn param(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(first(pairs_of(&field(&args[0], "params")?)?, args[1].as_str()?))
}

fn query(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(first(pairs_of(&field(&args[0], "query")?)?, args[1].as_str()?))
}

fn cookie(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let sent = lookup(&args[0], "headers", "cookie")?.unwrap_or_default();
    let name = args[1].as_str()?;
    let found = sent.split(';').filter_map(|c| message::blank_trimmed(c).split_once('=')).find(|(n, _)| *n == name);
    Ok(text_or_missing(found.map(|(_, v)| decode(v))))
}

fn has_type(message: &Value, wanted: &str) -> Result<bool> {
    let sent = lookup(message, "headers", "content-type")?.unwrap_or_default().to_ascii_lowercase();
    let sent = sent.split(';').next().unwrap_or_default().trim().to_string();
    Ok(sent == wanted || (wanted == "application/json" && sent.ends_with("+json")))
}

fn form_pairs(request: &Value) -> Result<Pairs> {
    if !has_type(request, "application/x-www-form-urlencoded")? {
        return Ok(vec![]);
    }
    Ok(pairs(&text_field(request, "body")?))
}

fn form(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(first(form_pairs(&args[0])?, args[1].as_str()?))
}

/// A browser says where a request comes from, and nothing else sends either
/// header. `same-site` is another site too, since a sibling name may be
/// somebody else's.
fn cross_site(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let request = &args[0];
    if matches!(text_field(request, "method")?.as_str(), "GET" | "HEAD" | "OPTIONS") {
        return Ok(Value::Bool(false));
    }
    let said = |name: &str| lookup(request, "headers", name);
    let foreign = match (said("sec-fetch-site")?, said("origin")?) {
        (Some(site), _) => !matches!(site.as_str(), "same-origin" | "none"),
        (None, Some(origin)) => {
            let from = origin.split_once("://").map(|(_, name)| name.to_ascii_lowercase());
            from.is_none() || from != said("host")?.map(|h| h.to_ascii_lowercase())
        }
        (None, None) => false,
    };
    Ok(Value::Bool(foreign))
}

/// The JSON body. Only a script on the same site may send this content type
/// without asking first, so insisting on it keeps another site's form out. A
/// body that will not do becomes text that says so, and the `as` that follows
/// refuses it with everything else.
fn json_body(request: &Value) -> Result<Json> {
    let body = text_field(request, "body")?;
    if body.trim().is_empty() {
        return Ok(Json::Null);
    }
    if !has_type(request, "application/json")? {
        return Ok(Json::String("a body that is not application/json".into()));
    }
    Ok(serde_json::from_str(&body).unwrap_or_else(|e| Json::String(format!("a body that is not JSON, {e}"))))
}

fn input(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let request = &args[0];
    let mut given = pairs_of(&field(request, "params")?)?;
    given.extend(pairs_of(&field(request, "query")?)?);
    given.extend(form_pairs(request)?);
    let mut out = serde_json::Map::new();
    for (name, kind) in Kind::table(&args[1])? {
        let value = match kind.base {
            Base::Body => json_body(request)?,
            _ => {
                let mut found = given.iter().filter(|(n, _)| *n == name).map(|(_, v)| kind.read(v));
                match (kind.many, kind.optional) {
                    (false, _) => found.next().unwrap_or(Json::Null),
                    (true, false) => Json::Array(found.collect()),
                    (true, true) => Some(found.collect::<Vec<_>>()).filter(|f| !f.is_empty()).map_or(Json::Null, Json::Array),
                }
            }
        };
        out.insert(name, value);
    }
    Ok(json(Json::Object(out)))
}

// ── building a response ────────────────────────────────────────────────

fn plus_header(response: &Value, name: &str, value: String) -> Result<Value> {
    check_header(name, &value)?;
    let mut headers = pairs_of(&field(response, "headers")?)?;
    if !name.eq_ignore_ascii_case("set-cookie") {
        headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }
    headers.push((name.to_ascii_lowercase(), value));
    Ok(record([
        ("body", field(response, "body")?),
        ("headers", pairs_value(&headers)),
        ("source", field(response, "source")?),
        ("status", field(response, "status")?),
    ]))
}

fn with_header(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    plus_header(&args[0], args[1].as_str()?, args[2].as_str()?.to_string())
}

fn with_cookie(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let name = args[1].as_str()?;
    if !header_fits(name, "") {
        return fail(format!("'{}' cannot name a cookie", name.escape_debug()));
    }
    let mut cookie = format!("{name}={}; Path=/; HttpOnly; SameSite=Lax", encode(args[2].as_str()?));
    if let Value::Dur(age) = &args[3] {
        cookie += &format!("; Max-Age={}", age.max(0.0).floor());
    }
    if args[4].as_bool()? {
        cookie += "; Secure";
    }
    plus_header(&args[0], "set-cookie", cookie)
}

fn file(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let (root, asked) = (args[0].as_str()?, args[1].as_str()?);
    let root = crate::sys::path_of(root);
    if !root.is_dir() {
        return fail(format!("there is no directory {} to serve", root.display()));
    }
    Ok(Value::opt(files::inside(Path::new(&root), asked).map(|p| Value::object(Source::File(p)))))
}

fn feed(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(Value::object(Source::Feed(args[0].clone())))
}

struct Room(RefCell<Vec<Listener>>);

struct Listener {
    to: SyncSender<String>,
    /// Gone once the connection is.
    here: Weak<()>,
}

impl Object for Room {
    fn type_name(&self) -> &str {
        "Room"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn room(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    Ok(Value::object(Room(RefCell::default())))
}

/// A listener that left, or fell a whole backlog behind, is dropped here. It
/// reconnects if it is still there.
fn publish(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let room: &Room = args[0].downcast()?;
    let event = server::event(&to_json(&args[1])?.to_string());
    let mut listeners = room.0.borrow_mut();
    listeners.retain(|l| l.to.try_send(event.clone()).is_ok());
    Ok(Value::Num(listeners.len() as f64))
}

fn subscribe(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    args[0].downcast::<Room>()?;
    let first = match &args[1] {
        Value::Missing => None,
        first => Some(server::event(&to_json(first)?.to_string())),
    };
    Ok(Value::object(Source::Room(args[0].clone(), first)))
}

// ── routing and serving ────────────────────────────────────────────────

fn find(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let (method, path) = (text_field(&args[0], "method")?, text_field(&args[0], "path")?);
    let patterns = args[1].to_values()?;
    let patterns: Vec<&str> = patterns.iter().map(Value::as_str).collect::<Result<_>>()?;
    if !path.starts_with('/') {
        return fail(format!("the path '{path}' does not start with /"));
    }
    let found = route::find(&method, &path, &patterns).map_err(|e| Error::new(e, 0).hint("\"GET /users/{id}\""))?;
    let (at, params, allow) = match found {
        route::Found::At(at, params) => (at as f64, params, String::new()),
        route::Found::WrongMethod(others) => (-1.0, vec![], others.join(", ")),
        route::Found::Nothing => (-1.0, vec![], String::new()),
    };
    Ok(record([("allow", Value::str(allow)), ("at", Value::Num(at)), ("params", pairs_value(&params))]))
}

fn words(value: &Value) -> Result<Vec<String>> {
    value.to_values()?.iter().map(|v| Ok(v.as_str()?.to_string())).collect()
}

/// `(port, answer, host, max_body, names)`, which `serve` and `start` share.
fn begin(args: &[Value]) -> Result<std::rc::Rc<Server>> {
    let port = args[0].as_count("a port")?;
    let port = u16::try_from(port).map_err(|_| Error::new(format!("{port} is not a port"), 0).hint("0 to 65535"))?;
    Server::start(args[2].as_str()?, port, args[3].as_count("max_body")?, words(&args[4])?, args[1].clone())
}

fn serve(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let server = begin(args)?;
    eprintln!("listening on {}", server.url());
    server.run(host)?;
    Ok(Value::Nil)
}

fn start(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    begin(args).map(|s| Value::object(Handle(s)))
}

fn run(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    args[0].downcast::<Handle>()?.0.run(host)?;
    Ok(Value::Nil)
}

fn stop(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    args[0].downcast::<Handle>()?.0.stop(host);
    Ok(Value::Nil)
}

fn url(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(Value::str(args[0].downcast::<Handle>()?.0.url()))
}

// ── addresses ──────────────────────────────────────────────────────────

fn parse_pairs(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(pairs_value(&pairs(args[0].as_str()?)))
}

/// A value as it reads in an address, or None when it is not there at all.
fn in_address(value: &Value) -> Result<Option<String>> {
    Ok(match to_json(value)? {
        Json::Null => None,
        Json::String(s) => Some(s),
        other => Some(other.to_string()),
    })
}

fn encode_value(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    match in_address(&args[0])? {
        // Encoding cannot hide these, and the path would mean another place.
        Some(text) if text == "." || text == ".." => fail(format!("'{text}' cannot be a segment of an address")),
        Some(text) => Ok(Value::str(encode(&text))),
        None => fail("a missing value has no place in an address"),
    }
}

fn search(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let mut parts = Vec::new();
    for (name, value) in crate::wire::entries(&args[0])? {
        let each = match &value {
            Value::List(_) => value.to_values()?,
            _ => vec![value],
        };
        for v in &each {
            parts.extend(in_address(v)?.map(|v| format!("{}={}", encode(&name), encode(&v))));
        }
    }
    Ok(Value::str(if parts.is_empty() { String::new() } else { format!("?{}", parts.join("&")) }))
}

#[cfg(test)]
mod tests;
