//! `monty mcp`: the Model Context Protocol over standard input and output,
//! as <https://modelcontextprotocol.io/specification/2026-07-28> has it. A
//! client of an earlier revision opens with `initialize` and is served by the
//! rules of the one agreed there.
//!
//! This process reads messages and runs nothing. Programs and analyses each
//! have a child process, so one that hangs or dies takes nothing with it.

mod tools;
mod worker;

use crate::mentat::lines::{self, Line};
use crate::out::{complain, reason};
use crate::session::private_pipes;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tools::Tools;
pub use worker::follow_owner;

const MODERN: &str = "2026-07-28";
/// The newest first.
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The revisions in which one line may hold several messages.
const BATCHED: &[&str] = &["2025-03-26", "2024-11-05"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";
const SUBSCRIPTION_KEY: &str = "io.modelcontextprotocol/subscriptionId";

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const NO_METHOD: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const NO_VERSION: i32 = -32022;

/// The longest message, in bytes.
const LONGEST: usize = 8 << 20;
/// How long a client may keep a list of tools, which is fixed in the binary.
const FRESH_MS: u64 = 3_600_000;
/// How long calls that are running have once the client has gone.
const LAST_CALLS: Duration = Duration::from_secs(5);

const INSTRUCTIONS: &str = "Monty is a small typed language for scientific work. \
Read monty_docs before writing any. Write a program with ? where you are unsure, give it to monty_check, \
ask monty_ask what fits each hole, and run its tests with monty_test. A guess is a Dist and has to be decided with @ before it is a bool. \
monty_eval and monty_test run code on this machine with the user's own access to files and the network.";

fn server_info() -> Value {
    json!({"name": "monty", "title": "Monty", "version": env!("CARGO_PKG_VERSION")})
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where replies go. Each message is one write under one lock, so two calls
/// that finish together never share a line.
#[derive(Clone)]
struct Wire(Arc<Mutex<File>>);

impl Wire {
    fn send(&self, message: &Value) {
        // A client that has gone also closes its end of standard input, and
        // that is where the server learns of it.
        let _ = held(&self.0).write_all((message.to_string() + "\n").as_bytes());
    }
}

/// Where the answer to one request goes, on its own or among a batch's.
#[derive(Clone)]
struct Outlet {
    wire: Wire,
    batch: Option<Arc<Mutex<Batch>>>,
}

struct Batch {
    waiting: usize,
    replies: Vec<Value>,
}

impl Outlet {
    /// None is a request that wants no answer after all.
    fn settle(&self, reply: Option<Value>) {
        let Some(batch) = &self.batch else {
            reply.iter().for_each(|r| self.wire.send(r));
            return;
        };
        let mut batch = held(batch);
        batch.waiting -= 1;
        batch.replies.extend(reply);
        if batch.waiting == 0 && !batch.replies.is_empty() {
            self.wire.send(&std::mem::take(&mut batch.replies).into());
        }
    }
}

fn failure(id: &Value, code: i32, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

/// Why a request is refused.
struct Fault {
    code: i32,
    message: String,
    data: Option<Value>,
}

fn fault(code: i32, message: impl Into<String>) -> Fault {
    Fault { code, message: message.into(), data: None }
}

/// The calls that are running, by the text of their ids, which keeps the
/// number 1 apart from the string "1".
type Running = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>;

struct Server {
    wire: Wire,
    /// What `initialize` settled on.
    legacy: Option<&'static str>,
    running: Running,
    listening: Vec<Value>,
    tools: Tools,
}

pub fn serve(root: Option<&String>) -> i32 {
    let root = Path::new(root.map_or(".", |r| r));
    let opened = root.canonicalize().and_then(|real| match real.is_dir() {
        true => Ok((real, private_pipes()?)),
        false => Err(std::io::Error::other("it is not a folder")),
    });
    let (root, (input, output)) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            complain!("error: cannot serve {}: {}", root.display(), reason(&e));
            return 2;
        }
    };
    let mut server = Server {
        wire: Wire(Arc::new(Mutex::new(output))),
        legacy: None,
        running: Running::default(),
        listening: vec![],
        tools: Tools::new(root),
    };
    let mut input = BufReader::new(input);
    loop {
        match lines::next(&mut input, LONGEST) {
            Ok(Line::Text(line)) => server.line(&line),
            Ok(Line::TooLong) => {
                let message = format!("a message is at most {} MiB", LONGEST >> 20);
                server.wire.send(&failure(&Value::Null, INVALID_REQUEST, message));
            }
            Ok(Line::End) | Err(_) => break,
        }
    }
    server.close();
    0
}

impl Server {
    fn outlet(&self) -> Outlet {
        Outlet { wire: self.wire.clone(), batch: None }
    }

    fn line(&mut self, line: &[u8]) {
        let message: Value = match serde_json::from_slice(line) {
            Ok(message) => message,
            Err(e) => return self.wire.send(&failure(&Value::Null, PARSE_ERROR, format!("Parse error: {e}"))),
        };
        let Value::Array(messages) = message else { return self.message(message, self.outlet()) };
        let refused = match self.legacy {
            Some(version) if BATCHED.contains(&version) => messages.is_empty().then_some("Invalid Request: an empty batch"),
            _ => Some("Invalid Request: this revision has one message a line"),
        };
        if let Some(why) = refused {
            return self.wire.send(&failure(&Value::Null, INVALID_REQUEST, why));
        }
        let waiting = messages.iter().filter(|m| wants_answer(m)).count();
        let batch = Some(Arc::new(Mutex::new(Batch { waiting, replies: vec![] })));
        for message in messages {
            self.message(message, Outlet { wire: self.wire.clone(), batch: batch.clone() });
        }
    }

    fn message(&mut self, message: Value, outlet: Outlet) {
        let invalid = |why: &str| Some(failure(&Value::Null, INVALID_REQUEST, format!("Invalid Request: {why}")));
        let Some(fields) = message.as_object() else {
            return outlet.settle(invalid("a message is a JSON object"));
        };
        if !fields.contains_key("method") && (fields.contains_key("result") || fields.contains_key("error")) {
            return;
        }
        let empty = Map::new();
        let params = match fields.get("params") {
            None => Some(&empty),
            Some(params) => params.as_object(),
        };
        let method = fields.get("method").and_then(Value::as_str);
        let Some(id) = fields.get("id") else {
            if let (Some(method), Some(params)) = (method, params) {
                self.notified(method, params);
            }
            return;
        };
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            return outlet.settle(invalid("an id is a string or a whole number"));
        }
        if fields.get("jsonrpc") != Some(&json!("2.0")) {
            return outlet.settle(Some(failure(id, INVALID_REQUEST, "Invalid Request: jsonrpc must be \"2.0\"")));
        }
        let Some(method) = method else {
            return outlet.settle(Some(failure(id, INVALID_REQUEST, "Invalid Request: method must be a string")));
        };
        let answer = match params {
            Some(params) => self.request(id, method, params, &outlet),
            None => Err(fault(INVALID_PARAMS, "Invalid params: params must be an object")),
        };
        match answer {
            Ok(None) => {}
            Ok(Some(result)) => outlet.settle(Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))),
            Err(f) => {
                let mut reply = failure(id, f.code, f.message);
                if let Some(data) = f.data {
                    reply["error"]["data"] = data;
                }
                outlet.settle(Some(reply));
            }
        }
    }

    fn notified(&mut self, method: &str, params: &Map<String, Value>) {
        if method != "notifications/cancelled" {
            return;
        }
        let Some(id) = params.get("requestId") else { return };
        self.listening.retain(|known| known != id);
        if let Some(cancelled) = held(&self.running).get(&id.to_string()) {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// A result, or None when it comes later.
    fn request(
        &mut self,
        id: &Value,
        method: &str,
        params: &Map<String, Value>,
        outlet: &Outlet,
    ) -> Result<Option<Value>, Fault> {
        if method == "initialize" {
            return self.initialize(params).map(Some);
        }
        let modern = is_modern(params)?;
        if !modern && self.legacy.is_none() && method != "ping" {
            let why = format!("Invalid params: open with initialize, or say {VERSION_KEY} in _meta");
            return Err(fault(INVALID_PARAMS, why));
        }
        match method {
            "ping" if !modern => Ok(Some(json!({}))),
            "server/discover" if modern => {
                let supported: Vec<&str> = [MODERN].iter().chain(LEGACY).copied().collect();
                Ok(Some(fresh(json!({
                    "supportedVersions": supported,
                    "capabilities": {"tools": {}},
                    "instructions": INSTRUCTIONS,
                }))))
            }
            "subscriptions/listen" if modern => {
                self.listening.push(id.clone());
                let params = json!({"_meta": {SUBSCRIPTION_KEY: id}, "notifications": {}});
                let method = "notifications/subscriptions/acknowledged";
                self.wire.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
                Ok(None)
            }
            "tools/list" => {
                if params.get("cursor").is_some_and(|c| !c.is_null()) {
                    return Err(fault(INVALID_PARAMS, "Invalid params: there is only one page of tools"));
                }
                let result = json!({"tools": tools::list()});
                Ok(Some(if modern { fresh(result) } else { result }))
            }
            "tools/call" => self.call(id, params, modern, outlet).map(|()| None),
            _ => Err(fault(NO_METHOD, format!("Method not found: {method}"))),
        }
    }

    fn initialize(&mut self, params: &Map<String, Value>) -> Result<Value, Fault> {
        let Some(wanted) = params.get("protocolVersion").and_then(Value::as_str) else {
            return Err(fault(INVALID_PARAMS, "Invalid params: initialize wants a protocolVersion"));
        };
        let agreed = LEGACY.iter().copied().find(|v| *v == wanted).unwrap_or(LEGACY[0]);
        self.legacy = Some(agreed);
        Ok(json!({
            "protocolVersion": agreed,
            "capabilities": {"tools": {}},
            "serverInfo": server_info(),
            "instructions": INSTRUCTIONS,
        }))
    }

    fn call(&mut self, id: &Value, params: &Map<String, Value>, modern: bool, outlet: &Outlet) -> Result<(), Fault> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Err(fault(INVALID_PARAMS, "Invalid params: name a tool"));
        };
        let none = Map::new();
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => &none,
            Some(Value::Object(arguments)) => arguments,
            Some(_) => return Err(fault(INVALID_PARAMS, "Invalid params: arguments must be an object")),
        };
        if !tools::known(name) {
            return Err(fault(INVALID_PARAMS, format!("Unknown tool: {name}")));
        }
        let key = id.to_string();
        let cancelled = Arc::new(AtomicBool::new(false));
        if held(&self.running).contains_key(&key) {
            return Err(fault(INVALID_REQUEST, format!("Invalid Request: a call with the id {key} is running")));
        }
        held(&self.running).insert(key.clone(), cancelled.clone());
        let (id, outlet, running) = (id.clone(), outlet.clone(), self.running.clone());
        let done = Box::new(move |answer: Option<tools::Answer>| {
            let gone = held(&running).remove(&key);
            // One the client gave up on is owed nothing, even if it finished.
            let wanted = gone.is_some_and(|c| !c.load(Ordering::Relaxed));
            let reply = answer.filter(|_| wanted).map(|a| {
                let result = if modern { complete(a.result()) } else { a.result() };
                json!({"jsonrpc": "2.0", "id": id, "result": result})
            });
            outlet.settle(reply);
        });
        self.tools.call(name, arguments, cancelled, done);
        Ok(())
    }

    /// Lets the calls that are nearly done finish, then stops everything.
    fn close(self) {
        let until = Instant::now() + LAST_CALLS;
        while !held(&self.running).is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        held(&self.running).values().for_each(|c| c.store(true, Ordering::Relaxed));
        self.tools.close();
        for id in &self.listening {
            let result = complete(json!({"_meta": {SUBSCRIPTION_KEY: id}}));
            self.wire.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        }
    }
}

/// Whether a message in a batch is one the batch has to wait for.
fn wants_answer(message: &Value) -> bool {
    match message.as_object() {
        None => true,
        Some(m) => m.contains_key("id") && (m.contains_key("method") || !(m.contains_key("result") || m.contains_key("error"))),
    }
}

/// Whether a request says for itself which revision it is written in.
fn is_modern(params: &Map<String, Value>) -> Result<bool, Fault> {
    let meta = params.get("_meta").and_then(Value::as_object);
    let field = |key: &str| meta.and_then(|m| m.get(key));
    let Some(version) = field(VERSION_KEY) else { return Ok(false) };
    let Some(version) = version.as_str() else {
        return Err(fault(INVALID_PARAMS, format!("Invalid params: {VERSION_KEY} must be a string")));
    };
    if version != MODERN {
        let supported: Vec<&str> = [MODERN].iter().chain(LEGACY).copied().collect();
        let data = Some(json!({"supported": supported, "requested": version}));
        return Err(Fault { data, ..fault(NO_VERSION, "Unsupported protocol version") });
    }
    if !field(CAPABILITIES_KEY).is_some_and(Value::is_object) {
        return Err(fault(INVALID_PARAMS, format!("Invalid params: _meta wants an object {CAPABILITIES_KEY}")));
    }
    Ok(true)
}

/// What every result of the current revision carries.
fn complete(mut result: Value) -> Value {
    result["resultType"] = "complete".into();
    result["_meta"][SERVER_KEY] = server_info();
    result
}

fn fresh(result: Value) -> Value {
    let mut result = complete(result);
    result["ttlMs"] = FRESH_MS.into();
    result["cacheScope"] = "public".into();
    result
}
