//! The page's side of a notebook, on a loopback port.
//!
//! Anything on the machine can reach the port and any site can aim a browser
//! at it. So a request has to know the session's token, name this server as
//! its host, and come from its own page.

use super::book::{Book, Output};
use super::bundle::{artifacts, bundle, operation, Artifact};
use super::document::{word, Change, Edits};
use super::html::{headings, markdown, provenance, Page, TYPES};
use super::run::{Event, Job, Shared};
use crate::repl::SOFT_KEYWORDS;
use base64::prelude::{Engine as _, BASE64_URL_SAFE_NO_PAD};
use monty_check::builtins::NAMES;
use monty_std::http::files;
use monty_std::http::message::{write_chunk, write_head, Length, Pairs, Peer, Refusal, Request};
use monty_syntax::cells::CellKind;
use monty_syntax::lexer::KEYWORDS;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, Cursor, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// More text than a person writes in one notebook.
const BODY: usize = 32 << 20;
const IDLE: Duration = Duration::from_secs(60);
/// A cell is parsed and checked on the thread that answers for it.
const STACK: usize = 256 << 20;
/// How many outputs of the terminal keep their pictures.
const ASIDES: usize = 50;

pub struct Server {
    shared: Arc<Shared>,
    address: SocketAddr,
    token: String,
    /// What the terminal has shown, whose pictures no cell holds.
    asides: Mutex<VecDeque<Output>>,
}

type Reply = Result<Value, String>;

impl Server {
    /// Listens on this port of the loopback address, or any free one for 0.
    pub fn start(shared: Arc<Shared>, port: u16) -> io::Result<Arc<Server>> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let mut secret = [0u8; 24];
        getrandom::fill(&mut secret).map_err(io::Error::other)?;
        let server = Arc::new(Server {
            shared,
            address: listener.local_addr()?,
            token: BASE64_URL_SAFE_NO_PAD.encode(secret),
            asides: Mutex::default(),
        });
        let own = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let own = own.clone();
                let _ = std::thread::Builder::new().stack_size(STACK).spawn(move || own.peer(stream));
            }
        });
        Ok(server)
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn page(&self) -> String {
        format!("{}/?token={}", self.base(), self.token)
    }

    pub fn url(&self, artifact: &Artifact) -> String {
        format!("/artifact/{}?token={}", artifact.token(), self.token)
    }

    fn peer(&self, stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(IDLE));
        let mut peer = Peer::new(Arc::new(stream));
        while peer.wait(IDLE, || false) {
            let request = match peer.request(BODY) {
                Ok(request) => request,
                Err(Refusal::Gone) => return,
                Err(Refusal::Status(status, why)) => {
                    let _ = answer(&mut &*peer.stream, status, &json!({"error": why}), false);
                    return;
                }
            };
            if self.handle(&mut &*peer.stream, &request).is_err() || !request.keep_alive {
                return;
            }
        }
    }

    /// Why a request is not from this notebook's own page.
    fn stranger(&self, request: &Request) -> bool {
        let port = self.address.port();
        let own = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        let host = request.header("host").is_some_and(|h| own.iter().any(|o| o == h));
        let origin = request.header("origin").is_none_or(|o| own.iter().any(|w| o == format!("http://{w}")));
        // A video in an editor's window comes from the editor's own origin.
        let origin = origin || request.path.starts_with("/artifact/");
        let given = request.header("x-monty-token");
        let given = given.or_else(|| request.query.iter().find(|(n, _)| n == "token").map(|(_, v)| v.as_str()));
        !host || !origin || !same(given.unwrap_or_default(), &self.token)
    }

    fn handle(&self, to: &mut &TcpStream, request: &Request) -> io::Result<()> {
        let keep = request.keep_alive;
        if self.stranger(request) {
            return answer(to, 403, &json!({"error": "open the address monty notebook printed"}), keep);
        }
        if request.method == "GET" || request.method == "HEAD" {
            return match request.path.as_str() {
                "/" => self.front(to, keep),
                "/api/notebook" => answer(to, 200, &self.payload(&self.shared.book()), keep),
                "/api/disk" => answer(to, 200, &json!({"changed": self.shared.book().moved_on()}), keep),
                path => match path.strip_prefix("/artifact/").and_then(|t| self.artifact(t)) {
                    Some(found) => send(to, request, found),
                    None => answer(to, 404, &json!({"error": "not found"}), keep),
                },
            };
        }
        if request.method != "POST" {
            return answer(to, 405, &json!({"error": "not found"}), keep);
        }
        let Ok(asked) = serde_json::from_str::<Value>(if request.body.is_empty() { "{}" } else { &request.body }) else {
            return answer(to, 400, &json!({"error": "the request is not JSON"}), keep);
        };
        let reply = match request.path.as_str() {
            "/api/run" => return self.run(to, &asked, keep),
            "/api/input" => return self.slide(to, &asked, keep),
            "/api/stop" => {
                self.shared.stop();
                Ok(json!({"ok": true}))
            }
            "/api/save" => self.save(&asked),
            "/api/structure" => self.structure(&asked),
            "/api/reload" => {
                let mut book = self.shared.book();
                book.reload().map(|()| self.payload(&book))
            }
            "/api/draft" => self.draft(&asked),
            "/api/preview" => Ok(json!({"html": markdown(text(&asked, "source"))})),
            "/api/eval" => self.aside(text(&asked, "source")),
            "/api/complete" => {
                let (reply, found) = channel();
                self.shared.send(Job::Complete(text(&asked, "text").into(), text(&asked, "line").into(), reply));
                Ok(json!({"candidates": found.recv().unwrap_or_default()}))
            }
            "/api/reveal" => {
                reveal(&self.shared.book().path);
                Ok(json!({"ok": true}))
            }
            _ => return answer(to, 404, &json!({"error": "not found"}), keep),
        };
        match reply {
            Ok(value) => answer(to, 200, &value, keep),
            Err(why) => answer(to, 409, &json!({"error": why}), keep),
        }
    }

    fn front(&self, to: &mut &TcpStream, keep: bool) -> io::Result<()> {
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(io::Error::other)?;
        let nonce = BASE64_URL_SAFE_NO_PAD.encode(raw);
        let policy = format!(
            "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; img-src 'self' data:; \
             media-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        let headers = [
            ("content-type".to_string(), "text/html; charset=utf-8".to_string()),
            ("content-security-policy".into(), policy),
            ("referrer-policy".into(), "no-referrer".into()),
            ("cache-control".into(), "no-store".into()),
        ];
        let page = page(&nonce);
        write_head(to, 200, &headers, Length::Known(page.len() as u64), keep)?;
        to.write_all(page.as_bytes())
    }

    fn artifact(&self, token: &str) -> Option<Artifact> {
        let book = self.shared.book();
        let shown = book.results.iter().flatten().flat_map(|r| &r.outputs).flat_map(artifacts);
        let asides = self.asides.lock().unwrap_or_else(|e| e.into_inner());
        shown.chain(asides.iter().flat_map(artifacts)).find(|a| a.token() == token)
    }

    pub fn payload(&self, book: &Book) -> Value {
        let mut out = payload(book, &|a| self.url(a));
        for (i, cell) in book.document.cells.iter().enumerate() {
            self.drawn(book, i, &mut out["cells"][i]);
            if cell.kind == CellKind::Markdown {
                out["cells"][i]["headings"] = json!(headings(&cell.text));
            }
        }
        out
    }

    fn cell(&self, book: &Book, index: usize) -> Value {
        let mut out = cell(book, index, &|a| self.url(a));
        self.drawn(book, index, &mut out);
        out
    }

    /// What this page needs and other frontends draw for themselves.
    fn drawn(&self, book: &Book, index: usize, out: &mut Value) {
        let cell = &book.document.cells[index];
        out["html"] = json!(match cell.kind {
            CellKind::Markdown => markdown(&cell.text),
            CellKind::Code => {
                let result = book.results[index].iter();
                let asked = result.clone().map(|r| provenance(&r.operations)).collect::<String>();
                self.html(result.flat_map(|r| &r.outputs)) + &asked
            }
        });
        out["needs"] = json!(book.analysis.cells[index].needs);
        if let Some(fields) = out.as_object_mut() {
            fields.shift_remove("outputs");
        }
    }

    fn html<'a>(&self, outputs: impl Iterator<Item = &'a Output>) -> String {
        let page = Page { urls: &|a| self.url(a), live: true };
        outputs.map(|o| page.output(o)).collect()
    }

    fn save(&self, asked: &Value) -> Reply {
        let mut book = self.shared.book();
        book.save(&edits(asked)?, text(asked, "revision"))?;
        Ok(self.payload(&book))
    }

    /// Takes unsaved edits and says which cells they leave behind.
    fn draft(&self, asked: &Value) -> Reply {
        let mut book = self.shared.book();
        book.draft(&edits(asked)?, text(asked, "revision"))?;
        Ok(self.payload(&book))
    }

    fn structure(&self, asked: &Value) -> Reply {
        let op = &asked["operation"];
        let index = || op["index"].as_u64().map(|i| i as usize).ok_or("unknown cell".to_string());
        let kind = if op["kind"] == "markdown" { CellKind::Markdown } else { CellKind::Code };
        let change = match text(op, "op") {
            "rename" => Change::Rename(index()?, op["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string)),
            "insert" => Change::Insert(op["after"].as_u64().map(|i| i as usize), kind),
            "delete" => Change::Delete(index()?),
            "kind" => Change::Convert(index()?, kind),
            other => return Err(format!("unknown structure operation '{other}'")),
        };
        let mut book = self.shared.book();
        let inserted = book.restructure(&edits(asked)?, change, text(asked, "revision"))?;
        let mut out = self.payload(&book);
        out["inserted"] = json!(inserted);
        Ok(out)
    }

    fn aside(&self, source: &str) -> Reply {
        let (reply, found) = channel();
        self.shared.send(Job::Aside(source.into(), reply));
        let (outputs, error) = found.recv().map_err(|_| "the notebook has stopped")?;
        let html = self.html(outputs.iter());
        let mut asides = self.asides.lock().unwrap_or_else(|e| e.into_inner());
        asides.extend(outputs);
        while asides.len() > ASIDES {
            asides.pop_front();
        }
        Ok(json!({"html": html, "error": error}))
    }

    fn run(&self, to: &mut &TcpStream, asked: &Value, keep: bool) -> io::Result<()> {
        let cells = match &asked["cells"] {
            Value::Null => None,
            cells => Some(cells.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|i| i as usize).collect()),
        };
        let taken = edits(asked).and_then(|e| self.shared.book().draft(&e, text(asked, "revision")));
        if let Err(why) = taken {
            return answer(to, 409, &json!({"error": why}), keep);
        }
        self.stream(to, |events| Job::Run(cells, events), keep)
    }

    fn slide(&self, to: &mut &TcpStream, asked: &Value, keep: bool) -> io::Result<()> {
        let name = text(asked, "binding").to_string();
        let value = asked["value"].as_f64().unwrap_or(f64::NAN);
        self.stream(to, |events| Job::Slide(name, value, events), keep)
    }

    /// A line of JSON for each cell as it settles, then the whole notebook.
    fn stream(&self, to: &mut &TcpStream, job: impl FnOnce(std::sync::mpsc::Sender<Event>) -> Job, keep: bool) -> io::Result<()> {
        let headers = [
            ("content-type".to_string(), "application/x-ndjson".to_string()),
            ("cache-control".into(), "no-store".into()),
        ];
        let (events, settled) = channel();
        self.shared.send(job(events));
        write_head(to, 200, &headers, Length::Chunked, keep)?;
        for event in settled {
            let (line, last) = match event {
                Event::Plan(cells) => (json!({"plan": cells}), false),
                Event::Cell(index) => {
                    let book = self.shared.book();
                    if index >= book.document.cells.len() {
                        continue;
                    }
                    (json!({"cell": self.cell(&book, index)}), false)
                }
                Event::Done(Ok(_)) => (json!({"notebook": self.payload(&self.shared.book())}), true),
                Event::Done(Err(why)) => (json!({"error": why, "notebook": self.payload(&self.shared.book())}), true),
            };
            write_chunk(to, format!("{line}\n").as_bytes())?;
            if last {
                break;
            }
        }
        to.write_all(b"0\r\n\r\n")
    }
}

/// Takes as long for a near miss as for a wild guess.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn text<'a>(from: &'a Value, name: &str) -> &'a str {
    from[name].as_str().unwrap_or_default()
}

fn edits(asked: &Value) -> Result<Edits, String> {
    let sources = asked["sources"].as_object().into_iter().flatten();
    sources
        .map(|(index, source)| {
            let index = index.parse().map_err(|_| "unknown cell")?;
            Ok((index, source.as_str().ok_or("cell source must be text")?.to_string()))
        })
        .collect()
}

fn answer(to: &mut &TcpStream, status: u16, value: &Value, keep: bool) -> io::Result<()> {
    let body = value.to_string();
    let headers = [("content-type".to_string(), "application/json".to_string()), ("cache-control".into(), "no-store".into())];
    write_head(to, status, &headers, Length::Known(body.len() as u64), keep)?;
    to.write_all(body.as_bytes())
}

fn send(to: &mut &TcpStream, request: &Request, artifact: Artifact) -> io::Result<()> {
    let headers: Pairs = vec![
        ("content-type".into(), artifact.mime().into()),
        ("content-security-policy".into(), "default-src 'none'; sandbox".into()),
    ];
    match &artifact {
        Artifact::Bytes(bytes, _) => {
            let etag = format!("\"{}\"", artifact.token());
            files::part(to, request, Cursor::new(bytes), bytes.len() as u64, &etag, 200, headers, request.keep_alive)
        }
        Artifact::File(path, _) if path.is_file() => files::send(to, request, path, 200, headers, request.keep_alive),
        Artifact::File(..) => answer(to, 404, &json!({"error": "the file is gone"}), request.keep_alive),
    }
}

pub fn payload(book: &Book, urls: &dyn Fn(&Artifact) -> String) -> Value {
    json!({
        "path": book.path,
        "name": book.path.file_name().unwrap_or_default().to_string_lossy(),
        "version": env!("CARGO_PKG_VERSION"),
        "vscode": format!("vscode://file{}", monty_std::http::message::encode(&book.path.to_string_lossy()).replace("%2F", "/")),
        "revision": book.saved,
        "unsaved": super::document::revision(&book.document.source) != book.saved,
        "structure_errors": book.problems(),
        "cells": (0..book.document.cells.len()).map(|i| cell(book, i, urls)).collect::<Vec<_>>(),
    })
}

pub fn cell(book: &Book, index: usize, urls: &dyn Fn(&Artifact) -> String) -> Value {
    let (cell, facts) = (&book.document.cells[index], &book.analysis.cells[index]);
    let result = book.results[index].as_ref();
    json!({
        "index": index,
        "kind": word(cell.kind),
        "name": cell.name,
        "marked": cell.marked,
        "source": cell.text,
        "start_line": cell.start_line,
        "definitions": facts.definitions,
        "references": facts.references,
        "effectful": facts.effectful,
        "identity": facts.identity.as_ref().map(|i| &i[..12]),
        "status": book.status(index).word(),
        "error": book.error(index),
        "seconds": result.map(|r| r.seconds),
        "operations": result.map(|r| r.operations.iter().map(operation).collect::<Vec<_>>()).unwrap_or_default(),
        "outputs": result.map(|r| r.outputs.iter().map(|o| bundle(o, urls)).collect::<Vec<_>>()).unwrap_or_default(),
    })
}

pub const STYLE: &str = concat!(include_str!("values.css"), include_str!("page.css"));
/// A bell curve in the accent, the one shape every uncertain value shares.
pub const ICON: &str = concat!(
    "data:image/svg+xml,%3Csvg xmlns=%27http://www.w3.org/2000/svg%27 viewBox=%270 0 32 32%27%3E",
    "%3Cpath d=%27M0 29C9 29 11 11 16 11S23 29 32 29Z%27 fill=%27%23cfe1f7%27/%3E",
    "%3Cpath d=%27M0 29C9 29 11 11 16 11S23 29 32 29%27 fill=%27none%27 stroke=%27%232a6db5%27 ",
    "stroke-width=%272.5%27 stroke-linecap=%27round%27/%3E%3C/svg%3E"
);

fn page(nonce: &str) -> String {
    let words = json!({
        "keywords": KEYWORDS.iter().chain(SOFT_KEYWORDS).collect::<Vec<_>>(),
        "builtins": NAMES.iter().chain(TYPES).collect::<Vec<_>>(),
    });
    include_str!("page.html")
        .replace("{{style}}", STYLE)
        .replace("{{icon}}", ICON)
        .replace("{{nonce}}", nonce)
        .replace("{{words}}", &words.to_string())
        .replace("{{script}}", include_str!("page.js"))
}

/// Shows a file in the system's file manager, or opens an address.
fn quietly(program: &str, args: &[&std::ffi::OsStr]) {
    let child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

fn reveal(path: &std::path::Path) {
    if cfg!(target_os = "macos") {
        quietly("open", &["-R".as_ref(), path.as_os_str()]);
    } else if let Some(folder) = path.parent() {
        quietly("xdg-open", &[folder.as_os_str()]);
    }
}

pub fn browse(url: &str) {
    quietly(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }, &[url.as_ref()]);
}
