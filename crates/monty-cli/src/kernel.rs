//! `monty kernel`: a notebook for an editor, one JSON object a line.
//!
//! A request is `{"id": ..., "method": ..., "params": {...}}`. A run says
//! which cells it means to run, then reports each as it settles, then answers.

use crate::interrupt;
use crate::notebook::book::Book;
use crate::notebook::run::{Event, Job, Runner, Shared};
use crate::notebook::server::{cell, payload, Server};
use crate::notebook::bundle::Artifact;
use crate::out::{complain, reason, BROKEN_PIPE};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::FromRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

pub fn serve(path: &str) -> i32 {
    interrupt::keep_running();
    let book = match Book::open(Path::new(path)) {
        Ok(book) => book,
        Err(e) => {
            complain!("error: cannot read '{path}': {e}");
            return 1;
        }
    };
    // A cell that reads or writes the standard streams would tear the
    // protocol, so it moves to copies of its own.
    // Safety: each copy is a fresh descriptor that nothing else owns.
    let (input, output) = unsafe {
        let (input, output) = (libc::dup(0), libc::dup(1));
        let nothing = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY);
        if input < 0 || output < 0 || nothing < 0 || libc::dup2(nothing, 0) < 0 || libc::dup2(2, 1) < 0 {
            complain!("error: {}", reason(&std::io::Error::last_os_error()));
            return 1;
        }
        libc::close(nothing);
        (File::from_raw_fd(input), File::from_raw_fd(output))
    };
    let (shared, jobs) = Shared::new(book);
    let server = match Server::start(shared.clone(), 0) {
        Ok(server) => server,
        Err(e) => {
            complain!("error: cannot listen on this machine: {}", reason(&e));
            return 1;
        }
    };
    let kernel = Arc::new(Kernel { shared: shared.clone(), server, output: Mutex::new(output), closed: AtomicBool::new(false) });
    let path = shared.book().path.clone();
    kernel.say(&json!({"event": "ready", "path": path, "artifacts": kernel.server.base()}));
    let reader = kernel.clone();
    // Checking a cell can recurse as deep as running it.
    let started = std::thread::Builder::new().stack_size(256 << 20).spawn(move || reader.listen(input));
    if let Err(e) = started {
        complain!("error: {}", reason(&e));
        return 1;
    }
    let mut runner = Runner::new(shared);
    while !kernel.closed.load(Ordering::Relaxed) {
        // An interrupt between runs is nothing to an editor's kernel.
        runner.serve(&jobs, || !kernel.closed.load(Ordering::Relaxed));
    }
    0
}

struct Kernel {
    shared: Arc<Shared>,
    server: Arc<Server>,
    output: Mutex<File>,
    closed: AtomicBool,
}

impl Kernel {
    /// One write a line, so that two threads never mix theirs.
    fn say(&self, value: &Value) {
        let mut out = self.output.lock().unwrap_or_else(|e| e.into_inner());
        if out.write_all(format!("{value}\n").as_bytes()).is_err() {
            std::process::exit(BROKEN_PIPE);
        }
    }

    fn url(&self, artifact: &Artifact) -> String {
        self.server.base() + &self.server.url(artifact)
    }

    fn close(&self) {
        self.shared.stop();
        self.closed.store(true, Ordering::Relaxed);
    }

    fn listen(self: Arc<Self>, input: File) {
        // Runs wait their turn here, so that a stop is heard during one.
        let (turns, waiting) = channel::<(Value, Job, std::sync::mpsc::Receiver<Event>)>();
        let own = self.clone();
        std::thread::spawn(move || {
            for (id, job, events) in waiting {
                own.shared.send(job);
                own.follow(&id, events);
            }
        });
        let mut lines = BufReader::new(input);
        let mut line = Vec::new();
        loop {
            line.clear();
            match lines.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return self.close(),
                Ok(_) => {}
            }
            if line.trim_ascii().is_empty() {
                continue;
            }
            let request: Value = match serde_json::from_slice(&line) {
                Ok(request) => request,
                Err(e) => {
                    self.say(&json!({"id": null, "error": format!("malformed request: {e}")}));
                    continue;
                }
            };
            let id = request["id"].clone();
            match self.asked(&request, &id, &turns) {
                Ok(true) => {}
                Ok(false) => return self.close(),
                Err(e) => self.say(&json!({"id": id, "error": e})),
            }
        }
    }

    /// False once the editor is done with the kernel.
    fn asked(
        &self,
        request: &Value,
        id: &Value,
        turns: &Sender<(Value, Job, std::sync::mpsc::Receiver<Event>)>,
    ) -> Result<bool, String> {
        let params = &request["params"];
        let method = request["method"].as_str().unwrap_or_default();
        if matches!(method, "run" | "input" | "notebook") {
            if let Some(source) = params["source"].as_str() {
                let mut book = self.shared.book();
                if source != book.document.source {
                    book.adopt(source.to_string());
                }
            }
        }
        let (events, settled) = channel();
        let job = match method {
            "run" => Job::Run(
                match &params["cells"] {
                    Value::Null => None,
                    Value::Array(cells) => {
                        let index = |c: &Value| c.as_u64().map(|i| i as usize).ok_or("unknown cell".to_string());
                        Some(cells.iter().map(index).collect::<Result<_, _>>()?)
                    }
                    _ => return Err("cells is a list of cell numbers".into()),
                },
                events,
            ),
            "input" => {
                let name = params["binding"].as_str().unwrap_or_default();
                Job::Slide(name.into(), params["value"].as_f64().unwrap_or(f64::NAN), events)
            }
            "notebook" => {
                self.say(&json!({"id": id, "result": self.payload(&[])}));
                return Ok(true);
            }
            "interrupt" => {
                self.shared.stop();
                self.say(&json!({"id": id, "result": {}}));
                return Ok(true);
            }
            "shutdown" => {
                self.say(&json!({"id": id, "result": {}}));
                return Ok(false);
            }
            other => return Err(format!("unknown method '{other}'")),
        };
        let _ = turns.send((id.clone(), job, settled));
        Ok(true)
    }

    fn follow(&self, id: &Value, events: std::sync::mpsc::Receiver<Event>) {
        for event in events {
            match event {
                Event::Plan(cells) => self.say(&json!({"id": id, "event": "plan", "cells": cells})),
                Event::Cell(index) => {
                    let book = self.shared.book();
                    if index < book.document.cells.len() {
                        let cell = cell(&book, index, &|a| self.url(a));
                        drop(book);
                        self.say(&json!({"id": id, "event": "cell", "cell": cell}));
                    }
                }
                Event::Done(Ok(ran)) => return self.say(&json!({"id": id, "result": self.payload(&ran)})),
                Event::Done(Err(e)) => return self.say(&json!({"id": id, "error": e})),
            }
        }
    }

    fn payload(&self, ran: &[usize]) -> Value {
        let mut out = payload(&self.shared.book(), &|a| self.url(a));
        out["ran"] = json!(ran);
        out
    }
}
