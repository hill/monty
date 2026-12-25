//! The client. TLS is rustls against the Mozilla roots.

use super::message::{header_fits, Pairs};
use super::server::while_serving;
use crate::sys::{make_parent, path_of};
use crate::wire::{fail, json};
use monty_vm::native::Host;
use monty_vm::value::{Json, Object};
use monty_vm::{Error, Result, Value};
use std::any::Any;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::OnceLock;
use std::time::Duration;
use ureq::http;

const REDIRECTS: u32 = 5;
const BODY_LIMIT: u64 = 64 * 1024 * 1024;
const LINE_LIMIT: u64 = 16 * 1024 * 1024;

/// One agent for the process, so connections are kept and used again.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(REDIRECTS)
            .user_agent(concat!("monty/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent()
    })
}

struct Ask {
    method: String,
    url: String,
    headers: Pairs,
    body: String,
    timeout: Duration,
    /// Whether `timeout` bounds the whole exchange or only each silence in it.
    endless: bool,
}

impl Ask {
    /// Reads the method, url, headers, body and timeout that open a call.
    fn read(args: &[Value], endless: bool) -> Result<Ask> {
        let url = args[1].as_str()?.to_string();
        let lower = url.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            return Err(Error::new(format!("'{url}' is not a web address"), 0).hint("https://example.org"));
        }
        let headers = super::pairs_of(&args[2])?;
        if let Some((name, _)) = headers.iter().find(|(n, v)| !header_fits(n, v)) {
            return fail(format!("the header '{}' would break the request", name.escape_debug()));
        }
        let timeout = match &args[4] {
            Value::Dur(s) if *s > 0.0 && *s < 1e9 => Duration::from_secs_f64(*s),
            _ => return fail("a timeout is a duration above 0s"),
        };
        Ok(Ask { method: args[0].as_str()?.to_uppercase(), url, headers, body: args[3].as_str()?.to_string(), timeout, endless })
    }

    fn send(&self) -> Result<http::Response<ureq::Body>> {
        let broke = |why: String| Error::new(format!("{} {}: {why}", self.method, self.url), 0);
        let mut request = http::Request::builder().method(self.method.as_str()).uri(&self.url);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let limit = Some(self.timeout);
        let wants_body = !self.body.is_empty() || matches!(self.method.as_str(), "POST" | "PUT" | "PATCH");
        let sent = if wants_body {
            let request = request.body(self.body.clone()).map_err(|e| broke(e.to_string()))?;
            let config = agent().configure_request(request).allow_non_standard_methods(true);
            let config = if self.endless { config.timeout_recv_response(limit).timeout_connect(limit) } else { config.timeout_global(limit) };
            agent().run(config.build())
        } else {
            let request = request.body(()).map_err(|e| broke(e.to_string()))?;
            let config = agent().configure_request(request).allow_non_standard_methods(true);
            let config = if self.endless { config.timeout_recv_response(limit).timeout_connect(limit) } else { config.timeout_global(limit) };
            agent().run(config.build())
        };
        sent.map_err(|e| broke(explain(&e)))
    }

    fn whole(&self) -> Result<Reply> {
        let mut response = self.send()?;
        let (status, headers) = (response.status().as_u16(), headers_of(&response));
        let mut bytes = Vec::new();
        let broke = |why: String| Error::new(format!("{} {}: {why}", self.method, self.url), 0);
        response
            .body_mut()
            .with_config()
            .limit(BODY_LIMIT)
            .reader()
            .read_to_end(&mut bytes)
            .map_err(|e| broke(format!("the body did not arrive whole, {e}")))?;
        let body = String::from_utf8(bytes)
            .map_err(|_| broke("the body is not UTF-8 text".into()).hint("http.download(url, path)"))?;
        Ok(Reply { status, headers, body })
    }
}

struct Reply {
    status: u16,
    headers: Pairs,
    body: String,
}

impl Reply {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// What went wrong, in the server's own words where it gave some.
    fn complaint(&self) -> String {
        let said: Json = serde_json::from_str(&self.body).unwrap_or(Json::Null);
        let mut out = said["error"].as_str().map_or_else(|| crate::wire::brief(&self.body), str::to_string);
        for issue in said["issues"].as_array().into_iter().flatten() {
            out += &format!("\n  {}: {}", issue["path"].as_str().unwrap_or("$"), issue["message"].as_str().unwrap_or("?"));
        }
        out
    }
}

fn explain(e: &ureq::Error) -> String {
    match e {
        ureq::Error::HostNotFound => "there is no such host".into(),
        ureq::Error::ConnectionFailed => "nothing answers there".into(),
        ureq::Error::Timeout(_) => "it took too long".into(),
        ureq::Error::TooManyRedirects => format!("it redirects more than {REDIRECTS} times"),
        other => other.to_string(),
    }
}

fn headers_of<T>(response: &http::Response<T>) -> Pairs {
    response
        .headers()
        .iter()
        .map(|(n, v)| (n.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect()
}

pub fn send(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let ask = Ask::read(args, false)?;
    let reply = while_serving(host, move || ask.whole())??;
    Ok(super::response_value(reply.status, &reply.headers, &reply.body))
}

/// A call to a JSON service. Null when the service says there is no such
/// thing, which it does with a 404 whose body is `null`.
pub fn call(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let body = crate::wire::to_json(&args[2])?;
    let mut headers = super::pairs_of(&args[3])?;
    headers.push(("accept".into(), "application/json".into()));
    let body = if body.is_null() { String::new() } else { body.to_string() };
    if !body.is_empty() {
        headers.push(("content-type".into(), "application/json".into()));
    }
    let args = [args[0].clone(), args[1].clone(), super::pairs_value(&headers), Value::str(body), args[4].clone()];
    let ask = Ask::read(&args, false)?;
    let place = format!("{} {}", ask.method, ask.url);
    let reply = while_serving(host, move || ask.whole())??;
    if reply.status == 404 && reply.body.trim() == "null" || reply.status == 204 {
        return Ok(json(Json::Null));
    }
    if !reply.ok() {
        return fail(format!("{place} answered {}: {}", reply.status, reply.complaint()));
    }
    match serde_json::from_str(&reply.body) {
        Ok(value) => Ok(json(value)),
        Err(e) => fail(format!("{place} did not answer with JSON: {e}")),
    }
}

/// A body still arriving. The reader leaves for as long as another thread is
/// reading from it.
pub struct Lines {
    place: String,
    from: RefCell<Option<Box<dyn BufRead + Send>>>,
}

impl Object for Lines {
    fn type_name(&self) -> &str {
        "_Lines"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn open(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let ask = Ask::read(args, true)?;
    let place = format!("{} {}", ask.method, ask.url);
    let response = while_serving(host, move || ask.send())??;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return fail(format!("{place} answered {status}"));
    }
    let from = Box::new(BufReader::new(response.into_body().into_reader()));
    Ok(Value::object(Lines { place, from: RefCell::new(Some(from)) }))
}

pub fn line(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let lines: &Lines = args[0].downcast()?;
    let Some(mut from) = lines.from.borrow_mut().take() else { return Ok(Value::Missing) };
    let (from, raw, read) = while_serving(host, move || {
        let mut raw = Vec::new();
        let read = (&mut from).take(LINE_LIMIT).read_until(b'\n', &mut raw);
        (from, raw, read)
    })?;
    let broke = |why: &str| Error::new(format!("{}: {why}", lines.place), 0);
    if read.map_err(|e| broke(&format!("the body stopped early, {e}")))? == 0 {
        return Ok(Value::Missing);
    }
    *lines.from.borrow_mut() = Some(from);
    let text = String::from_utf8(raw).map_err(|_| broke("the body is not UTF-8 text"))?;
    Ok(Value::str(text.trim_end_matches('\n').trim_end_matches('\r')))
}

/// Saves a body to a file, which it only becomes once all of it is there.
pub fn download(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = path_of(args[1].as_str()?);
    let ask = Ask::read(&[Value::str("GET"), args[0].clone(), args[2].clone(), Value::str(""), args[3].clone()], true)?;
    make_parent(&path)?;
    let saved = while_serving(host, move || {
        let mut response = ask.send()?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return fail(format!("GET {} answered {status}", ask.url));
        }
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".part");
        let part = path.with_file_name(name);
        let copied = std::fs::File::create(&part).and_then(|mut file| {
            let n = std::io::copy(&mut response.body_mut().as_reader(), &mut file)?;
            file.flush()?;
            std::fs::rename(&part, &path)?;
            Ok(n)
        });
        copied.map_err(|e| {
            let _ = std::fs::remove_file(&part);
            Error::new(format!("cannot save {} to {}: {e}", ask.url, path.display()), 0)
        })
    })??;
    Ok(Value::Num(saved as f64))
}
