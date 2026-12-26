//! The heavy models, in a process of their own that speaks JSON lines. Each
//! request is one object with an `id`, an `op` and that op's arguments, and
//! each reply is one with the same `id` and a `result` or an `error`.

use crate::host::{ready, reason};
use crate::value::Json;
use crate::{Error, Result};
use serde_json::json;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

/// The worker that `monty setup` installs.
pub const SCRIPT: &str = include_str!("worker.py");

/// The folder `monty setup` builds. `MONTY_RUNTIME` names another.
pub fn runtime() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("MONTY_RUNTIME").unwrap_or_else(|| {
        var("XDG_DATA_HOME").unwrap_or_else(|| crate::host::expand("~/.local/share")).join("monty/runtime")
    })
}

fn python(folder: &Path) -> PathBuf {
    folder.join(".venv/bin/python")
}

/// Whether `monty setup` has finished here.
pub fn installed() -> bool {
    python(&runtime()).exists()
}

/// The command in `MONTY_WORKER`, for a program with models of its own.
pub fn named() -> Option<String> {
    std::env::var("MONTY_WORKER").ok().filter(|c| !c.trim().is_empty())
}

struct Worker {
    child: Child,
    to: ChildStdin,
    from: ChildStdout,
    /// What has arrived after the last whole line.
    held: Vec<u8>,
    asked: u64,
    named: Option<String>,
    /// What it said of itself when it started.
    hello: Json,
}

/// The process group of the running worker, or 0.
static GROUP: AtomicI32 = AtomicI32::new(0);

/// Stops the worker of a process that is about to end where it stands. Left
/// alone, the worker would finish what it was asked first, which can take
/// minutes. Safe to call from a signal handler.
pub fn abandon() {
    let group = GROUP.swap(0, Ordering::Relaxed);
    if group != 0 {
        // Safety: kill is allowed in a handler, and the group is one this
        // process made and has not waited for.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
}

/// One for the whole process, because the models in it fill gigabytes.
static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

impl Drop for Worker {
    fn drop(&mut self) {
        abandon();
        let _ = self.child.wait();
    }
}

impl Worker {
    fn start(named: Option<String>) -> Result<Worker> {
        let mut command = match &named {
            Some(line) => {
                let mut c = Command::new("sh");
                c.args(["-c", line]);
                c
            }
            None => {
                let folder = runtime();
                if !installed() {
                    return Err(Error::new("the models that read pictures and recordings are not installed", 0)
                        .hint("monty setup, or provide a layer for Model"));
                }
                let script = folder.join("worker.py");
                // The two halves of one protocol have to be of one version.
                if std::fs::read_to_string(&script).ok().as_deref() != Some(SCRIPT) {
                    std::fs::write(&script, SCRIPT)
                        .map_err(|e| Error::new(format!("cannot write {}: {}", script.display(), reason(&e)), 0))?;
                }
                let mut c = Command::new(python(&folder));
                // The detector leaves its weights in the folder it runs in.
                c.arg(&script).current_dir(&folder);
                c
            }
        };
        // A group of its own keeps Ctrl-C for the program, which then stops
        // the worker itself.
        let started = command.process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
        let mut child = started.map_err(|e| Error::new(format!("could not start the media worker: {}", reason(&e)), 0))?;
        // The group, because a command in MONTY_WORKER runs under a shell.
        GROUP.store(child.id() as i32, Ordering::Relaxed);
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Error::new("could not start the media worker", 0));
        };
        let mut w = Worker { child, to, from, held: vec![], asked: 0, named, hello: Json::Null };
        w.hello = w.request("hello", json!({}))?.map_err(refused)?;
        Ok(w)
    }

    /// The inner error is the worker's own refusal, after which it is ready for
    /// the next request. The outer one leaves the conversation in the middle of
    /// something.
    fn request(&mut self, op: &str, mut request: Json) -> Result<std::result::Result<Json, String>> {
        self.asked += 1;
        request["id"] = self.asked.into();
        request["op"] = op.into();
        let sent = writeln!(self.to, "{request}").and_then(|()| self.to.flush());
        let line = if sent.is_ok() { self.line()? } else { None };
        let Some(line) = line else {
            let hint = if self.named.is_some() { "run the command in MONTY_WORKER to see why" } else { "monty setup" };
            return Err(Error::new("the media worker died", 0).hint(hint));
        };
        let Ok(mut reply) = serde_json::from_slice::<Json>(&line) else {
            return Err(Error::new("the media worker sent an invalid reply", 0));
        };
        if reply["id"] != self.asked {
            return Err(Error::new("the media worker replied to the wrong request", 0));
        }
        if let Some(e) = reply.get("error") {
            return Ok(Err(e.as_str().map_or_else(|| e.to_string(), str::to_string)));
        }
        Ok(Ok(reply["result"].take()))
    }

    /// The next line, or None once the worker has gone.
    fn line(&mut self) -> Result<Option<Vec<u8>>> {
        let mut looked = 0;
        loop {
            if let Some(at) = self.held[looked..].iter().position(|b| *b == b'\n') {
                return Ok(Some(self.held.drain(..=looked + at).collect()));
            }
            looked = self.held.len();
            ready(self.from.as_raw_fd(), None)?;
            let mut chunk = [0; 16384];
            match self.from.read(&mut chunk) {
                Ok(0) | Err(_) => return Ok(None),
                Ok(n) => self.held.extend(&chunk[..n]),
            }
        }
    }
}

fn refused(said: String) -> Error {
    Error::new(format!("media worker: {said}"), 0)
}

fn with<T>(f: impl FnOnce(&mut Worker) -> Result<T>) -> Result<T> {
    let mut held = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
    let named = named();
    if held.as_ref().is_some_and(|w| w.named != named) {
        *held = None;
    }
    let worker = match &mut *held {
        Some(w) => w,
        none => none.insert(Worker::start(named)?),
    };
    let out = f(worker);
    if out.is_err() {
        *held = None;
    }
    out
}

pub fn request(op: &str, request: Json) -> Result<Json> {
    with(|w| w.request(op, request))?.map_err(refused)
}

/// What the worker says of the model behind an op, such as its `id`.
pub fn about(op: &str) -> Result<Json> {
    with(|w| Ok(w.hello["models"][op].clone()))
}
