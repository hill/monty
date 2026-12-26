//! `monty lsp`, a language server over stdio.
//!
//! One thread reads and one answers. Diagnostics wait until nothing else is
//! queued, so a burst of typing is checked once.

pub(crate) mod analysis;
mod features;
pub(crate) mod hints;
pub(crate) mod members;
mod rename;
pub(crate) mod text;
mod uri;
mod wire;
pub(crate) mod words;

use crate::lint::{Finding, Severity};
use analysis::{Analysis, Open, World};
use features::View;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, TryRecvError};
use text::Program;
use uri::path_of;
use wire::Incoming;

type Answer = Result<Value, (i64, String)>;

pub fn serve() -> i32 {
    let (sender, inbox) = channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Ok(Some(message)) = wire::read(&mut input) {
            if sender.send(message).is_err() {
                return;
            }
        }
    });
    let mut server = Server::default();
    loop {
        let message = match inbox.try_recv() {
            Ok(message) => message,
            Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {
                server.publish();
                match inbox.recv() {
                    Ok(message) => message,
                    Err(_) => break,
                }
            }
        };
        match message {
            Incoming::Garbled(why) => wire::answer(Value::Null, Err((wire::PARSE_ERROR, why))),
            Incoming::Message(message) => {
                if server.receive(message) {
                    break;
                }
            }
        }
    }
    // The protocol asks for a failure when nobody said goodbye.
    i32::from(!server.leaving)
}

struct Cell {
    uri: String,
    code: bool,
}

#[derive(Default)]
struct Server {
    ready: bool,
    leaving: bool,
    roots: Vec<std::path::PathBuf>,
    /// The text of every open document and of every cell.
    texts: BTreeMap<String, String>,
    notebooks: BTreeMap<String, Vec<Cell>>,
    /// The last version of each program that parsed.
    good: HashMap<String, Analysis>,
    /// Programs whose diagnostics are out of date.
    stale: BTreeSet<String>,
    /// Where each program last put diagnostics.
    marked: HashMap<String, BTreeSet<String>>,
}

impl Server {
    /// Handles one message, and says whether it was the last.
    fn receive(&mut self, message: Value) -> bool {
        let id = message.get("id").filter(|id| id.is_string() || id.is_number()).cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // An answer to something the server asked has an id and no
            // method. This server asks nothing, and still must not answer it.
            let reply = message.get("result").is_some() || message.get("error").is_some();
            if !reply {
                let why = "a message is an object with a method".to_string();
                wire::answer(id.unwrap_or(Value::Null), Err((wire::INVALID_REQUEST, why)));
            }
            return false;
        };
        let method = method.to_string();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        if method == "exit" {
            return true;
        }
        let Some(id) = id else {
            if self.ready {
                let _ = catch_unwind(AssertUnwindSafe(|| self.note(&method, &params)));
            }
            return false;
        };
        let answer = if method == "initialize" {
            Ok(self.initialize(&params))
        } else if !self.ready {
            Err((wire::NOT_INITIALIZED, "initialize comes first".to_string()))
        } else if self.leaving {
            Err((wire::INVALID_REQUEST, "the server is shutting down".to_string()))
        } else {
            let done = catch_unwind(AssertUnwindSafe(|| self.request(&method, &params)));
            done.unwrap_or_else(|_| Err((wire::INTERNAL_ERROR, format!("{method} failed inside monty"))))
        };
        wire::answer(id, answer);
        false
    }

    fn initialize(&mut self, params: &Value) -> Value {
        self.ready = true;
        let folders = params["workspaceFolders"].as_array().into_iter().flatten().filter_map(|f| f["uri"].as_str());
        self.roots = folders.filter_map(path_of).collect();
        if self.roots.is_empty() {
            self.roots.extend(params["rootUri"].as_str().and_then(path_of));
        }
        json!({
            "capabilities": {
                "positionEncoding": "utf-16",
                "textDocumentSync": {"openClose": true, "change": 2},
                "notebookDocumentSync": {
                    "notebookSelector": [{"notebook": {"notebookType": "monty-notebook"}, "cells": [{"language": "monty"}]}],
                },
                "hoverProvider": true,
                "definitionProvider": true,
                "completionProvider": {"triggerCharacters": [".", "(", ",", "@"]},
                "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
                "documentSymbolProvider": true,
                "documentFormattingProvider": true,
                "renameProvider": {"prepareProvider": true},
                "semanticTokensProvider": {
                    "legend": {"tokenTypes": ["type"], "tokenModifiers": []},
                    "full": true,
                },
            },
            "serverInfo": {"name": "monty", "version": env!("CARGO_PKG_VERSION")},
        })
    }

    // ── documents ──────────────────────────────────────────────────────

    fn note(&mut self, method: &str, params: &Value) {
        let document = &params["textDocument"];
        let uri = document["uri"].as_str().unwrap_or_default().to_string();
        match method {
            "textDocument/didOpen" => {
                if let Some(text) = document["text"].as_str().filter(|_| !uri.is_empty()) {
                    self.texts.insert(uri, text.to_string());
                    self.changed();
                }
            }
            "textDocument/didChange" => {
                if self.texts.contains_key(&uri) {
                    self.edit(&uri, &params["contentChanges"]);
                    self.changed();
                }
            }
            "textDocument/didClose" => {
                self.texts.remove(&uri);
                self.forget(&uri);
                self.changed();
            }
            "notebookDocument/didOpen" => self.notebook_opened(params),
            "notebookDocument/didChange" => self.notebook_changed(params),
            "notebookDocument/didClose" => {
                if let Some(uri) = params["notebookDocument"]["uri"].as_str() {
                    for cell in self.notebooks.remove(uri).into_iter().flatten() {
                        self.texts.remove(&cell.uri);
                    }
                    self.forget(uri);
                    self.changed();
                }
            }
            _ => {}
        }
    }

    /// Any file can use any other, so a change to one dates them all.
    fn changed(&mut self) {
        self.stale = self.programs();
    }

    fn programs(&self) -> BTreeSet<String> {
        let cells: BTreeSet<&String> = self.notebooks.values().flatten().map(|c| &c.uri).collect();
        let documents = self.texts.keys().filter(|uri| !cells.contains(uri) && !self.notebooks.contains_key(*uri));
        documents.chain(self.notebooks.keys()).cloned().collect()
    }

    fn forget(&mut self, program: &str) {
        self.good.remove(program);
        for uri in self.marked.remove(program).unwrap_or_default() {
            wire::notify("textDocument/publishDiagnostics", json!({"uri": uri, "diagnostics": []}));
        }
    }

    fn edit(&mut self, uri: &str, changes: &Value) {
        for change in changes.as_array().into_iter().flatten() {
            let Some(text) = change["text"].as_str() else { continue };
            let Some(current) = self.texts.get_mut(uri) else { return };
            let range = &change["range"];
            if range.is_null() {
                *current = text.to_string();
                continue;
            }
            let program = Program::document(uri, None, std::mem::take(current));
            let bounds = program.offset(uri, &range["start"]).zip(program.offset(uri, &range["end"]));
            *current = match bounds {
                Some((start, end)) if start <= end => {
                    program.text(0, start) + text + &program.text(end, program.chars.len())
                }
                _ => program.source,
            };
        }
    }

    fn notebook_opened(&mut self, params: &Value) {
        let Some(uri) = params["notebookDocument"]["uri"].as_str() else { return };
        self.open_cells(&params["cellTextDocuments"]);
        let cells = read_cells(&params["notebookDocument"]["cells"]);
        // The same file may have been open as text a moment ago.
        self.forget(uri);
        self.notebooks.insert(uri.to_string(), cells);
        self.changed();
    }

    fn open_cells(&mut self, documents: &Value) {
        for d in documents.as_array().into_iter().flatten() {
            if let (Some(uri), Some(text)) = (d["uri"].as_str(), d["text"].as_str()) {
                self.texts.insert(uri.to_string(), text.to_string());
            }
        }
    }

    fn notebook_changed(&mut self, params: &Value) {
        let Some(uri) = params["notebookDocument"]["uri"].as_str() else { return };
        if !self.notebooks.contains_key(uri) {
            return;
        }
        let cells = &params["change"]["cells"];
        let structure = &cells["structure"];
        self.open_cells(&structure["didOpen"]);
        if let Some(list) = self.notebooks.get_mut(uri).filter(|_| structure["array"].is_object()) {
            let number = |v: &Value| v.as_u64().unwrap_or(0) as usize;
            let start = number(&structure["array"]["start"]).min(list.len());
            let end = start.saturating_add(number(&structure["array"]["deleteCount"])).min(list.len());
            list.splice(start..end, read_cells(&structure["array"]["cells"]));
        }
        for closed in structure["didClose"].as_array().into_iter().flatten() {
            self.texts.remove(closed["uri"].as_str().unwrap_or_default());
        }
        for change in cells["textContent"].as_array().into_iter().flatten() {
            let cell = change["document"]["uri"].as_str().unwrap_or_default().to_string();
            self.edit(&cell, &change["changes"]);
        }
        self.changed();
    }

    fn world(&self) -> World {
        let cells: BTreeSet<&String> = self.notebooks.values().flatten().map(|c| &c.uri).collect();
        let files = self.texts.iter().filter(|(uri, _)| !cells.contains(uri));
        let open = files.filter_map(|(uri, source)| {
            Some(Open { uri: uri.clone(), path: path_of(uri)?, source: source.clone() })
        });
        World { open: open.collect(), roots: self.roots.clone() }
    }

    /// The program a document is, or is a cell of.
    fn program(&self, uri: &str) -> Option<Program> {
        let owner = self.notebooks.iter().find(|(name, cells)| *name == uri || cells.iter().any(|c| c.uri == uri));
        if let Some((name, cells)) = owner {
            let code = cells.iter().filter(|c| c.code);
            let texts: Vec<(String, String)> =
                code.filter_map(|c| Some((c.uri.clone(), self.texts.get(&c.uri)?.clone()))).collect();
            return Some(Program::notebook(name, path_of(name), &texts));
        }
        Some(Program::document(uri, path_of(uri), self.texts.get(uri)?.clone()))
    }

    // ── diagnostics ────────────────────────────────────────────────────

    /// Checks a program unless the last good version is this one, and gives
    /// back a mistake that kept it from parsing.
    fn refresh(&mut self, program: Program, again: bool) -> Option<(Program, Finding)> {
        let uri = program.uri.clone();
        if !again && self.good.get(&uri).is_some_and(|g| g.program.source == program.source) {
            return None;
        }
        match Analysis::of(&self.world(), program) {
            Ok(mut fresh) => {
                if let Some(old) = self.good.get(&uri).filter(|_| fresh.findings.iter().any(|f| f.severity != Severity::Warning)) {
                    for (name, needs) in &old.needs {
                        fresh.needs.entry(name.clone()).or_insert_with(|| needs.clone());
                    }
                }
                self.good.insert(uri, fresh);
                None
            }
            Err(failed) => Some(failed),
        }
    }

    fn publish(&mut self) {
        for uri in std::mem::take(&mut self.stale) {
            let Some(program) = self.program(&uri) else { continue };
            let checked = catch_unwind(AssertUnwindSafe(|| self.refresh(program, true)));
            let Ok(failed) = checked else { continue };
            let mut found: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            let (program, findings) = match &failed {
                Some((program, finding)) => (program, std::slice::from_ref(finding)),
                None => match self.good.get(&uri) {
                    Some(good) => (&good.program, &good.findings[..]),
                    None => continue,
                },
            };
            for span in &program.spans {
                found.insert(span.uri.clone(), Vec::new());
            }
            for f in findings {
                let (document, diagnostic) = diagnostic(program, f);
                found.entry(document).or_default().push(diagnostic);
            }
            let now: BTreeSet<String> = found.keys().cloned().collect();
            for gone in self.marked.insert(uri, now.clone()).unwrap_or_default().difference(&now) {
                wire::notify("textDocument/publishDiagnostics", json!({"uri": gone, "diagnostics": []}));
            }
            for (document, diagnostics) in found {
                wire::notify("textDocument/publishDiagnostics", json!({"uri": document, "diagnostics": diagnostics}));
            }
        }
    }

    // ── requests ───────────────────────────────────────────────────────

    fn request(&mut self, method: &str, params: &Value) -> Answer {
        if method == "shutdown" {
            self.leaving = true;
            return Ok(Value::Null);
        }
        const KNOWN: &[&str] = &[
            "textDocument/hover",
            "textDocument/definition",
            "textDocument/completion",
            "textDocument/signatureHelp",
            "textDocument/documentSymbol",
            "textDocument/formatting",
            "textDocument/prepareRename",
            "textDocument/rename",
            "textDocument/semanticTokens/full",
        ];
        if !KNOWN.contains(&method) {
            return Err((wire::METHOD_NOT_FOUND, format!("no method {method}")));
        }
        let bad = |why: &str| (wire::INVALID_PARAMS, why.to_string());
        let uri = params["textDocument"]["uri"].as_str().ok_or_else(|| bad("textDocument.uri is missing"))?;
        let program = self.program(uri).ok_or_else(|| bad("that document is not open"))?;
        let text = self.texts.get(uri).cloned().unwrap_or_default();
        match method {
            "textDocument/documentSymbol" => return Ok(json!(features::symbols(&text).unwrap_or_default())),
            "textDocument/formatting" => return Ok(formatted(uri, &text)),
            _ => {}
        }
        let owner = program.uri.clone();
        let failed = self.refresh(program, false);
        let world = self.world();
        let good = self.good.get(&owner);
        let program = match (&failed, good) {
            (Some((program, _)), _) => program,
            (None, Some(good)) => &good.program,
            (None, None) => return Ok(Value::Null),
        };
        if method == "textDocument/semanticTokens/full" {
            return Ok(json!({"data": good.map(|g| features::types_named(g, uri)).unwrap_or_default()}));
        }
        let offset = program.offset(uri, &params["position"]).ok_or_else(|| bad("position is not in the document"))?;
        let view = View { world: &world, program, good };
        Ok(match method {
            "textDocument/hover" => json!(view.hover(offset)),
            "textDocument/definition" => json!(view.definition(offset)),
            "textDocument/completion" => json!(view.complete(offset)),
            "textDocument/signatureHelp" => json!(view.signature(offset)),
            _ => {
                let refused = |why: String| (wire::REQUEST_FAILED, why);
                let good = match (&failed, good) {
                    (None, Some(good)) => good,
                    (Some((_, f)), _) => return Err(refused(format!("line {} has to parse first. {}", f.line, f.message))),
                    (None, None) => return Ok(Value::Null),
                };
                if method == "textDocument/prepareRename" {
                    return rename::prepare(good, offset).map_err(refused);
                }
                let new = params["newName"].as_str().ok_or_else(|| bad("newName is missing"))?;
                rename::rename(&world, good, offset, new).map_err(refused)?
            }
        })
    }
}

fn read_cells(cells: &Value) -> Vec<Cell> {
    let cell = |c: &Value| Some(Cell { uri: c["document"].as_str()?.to_string(), code: c["kind"].as_u64() == Some(2) });
    cells.as_array().into_iter().flatten().filter_map(cell).collect()
}

fn diagnostic(program: &Program, f: &Finding) -> (String, Value) {
    let (start, end) = match (f.line, f.col) {
        (0, _) => (0, 0),
        (line, 0) => program.line_of_mistake(line),
        (line, col) => (program.at(line, col), program.at(line, f.end.max(col + 1))),
    };
    let (uri, range) = program.range(start, end);
    let hint = f.hint.as_ref().map(|h| format!(" (try: {h})")).unwrap_or_default();
    // A hole is meant to be there while the code is being written.
    let severity = match f.severity { Severity::Error => 1, Severity::Warning => 2, Severity::Hole => 3 };
    let diagnostic = json!({"range": range, "severity": severity, "source": "monty", "message": format!("{}{hint}", f.message)});
    (uri.to_string(), diagnostic)
}

/// One edit for the whole document, or none when nothing would change. Code
/// that does not parse has no format yet.
fn formatted(uri: &str, text: &str) -> Value {
    let Ok(mut new) = monty_syntax::format_source(text) else { return Value::Null };
    // A cell has no line after its last.
    if !uri.starts_with("file:") && !text.ends_with('\n') {
        new.truncate(new.trim_end().len());
    }
    if new == text {
        return json!([]);
    }
    let program = Program::document(uri, None, text.to_string());
    json!([{"range": program.range(0, program.chars.len()).1, "newText": new}])
}
