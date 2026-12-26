//! Commands that take one program.

use crate::engine::{Engine, Stop};
use crate::facts;
use monty_check::nearest::nearest;
use crate::out::{complain, reason, say};
use crate::{interrupt, COMMANDS};
use std::io::{ErrorKind, Read};
use std::path::Path;

/// Reads a program named on the command line. Failing that, says why and
/// gives the exit status.
fn source(path: &str) -> Result<String, i32> {
    let error = match std::fs::read(path) {
        Ok(bytes) => {
            return String::from_utf8(bytes).map_err(|_| {
                complain!("error: cannot read '{path}': it is not UTF-8 text");
                1
            })
        }
        Err(e) => e,
    };
    match error.kind() {
        ErrorKind::NotFound => {
            // Only a bare word could have been meant as a command.
            let bare = !path.contains(['/', '.']);
            let words = COMMANDS.iter().map(|c| c.name).filter(|n| !n.starts_with('-'));
            match nearest(path, words).filter(|_| bare) {
                Some(close) => complain!("error: no such command or file '{path}'\n  try: monty {close}"),
                None => complain!("error: no such file '{path}'"),
            }
        }
        ErrorKind::IsADirectory => complain!("error: '{path}' is a directory, not a monty file"),
        ErrorKind::PermissionDenied => complain!("error: cannot read '{path}': permission denied"),
        _ => complain!("error: cannot read '{path}': {}", reason(&error)),
    }
    Err(1)
}

fn finish(result: Result<Option<String>, Stop>) -> i32 {
    match result {
        Ok(value) => {
            if let Some(value) = value {
                say!("{value}");
            }
            0
        }
        Err(Stop::Error(message)) => {
            complain!("{message}");
            1
        }
        Err(Stop::Interrupted) => interrupt::STATUS,
    }
}

pub fn file(path: &str, args: &[String], seed: Option<u64>) -> i32 {
    let source = match source(path) {
        Ok(source) => source,
        Err(status) => return status,
    };
    let mut engine = Engine::file(Path::new(path));
    engine.set_args(args);
    if let Some(seed) = seed {
        engine.seed(seed);
    }
    finish(engine.start(&source))
}

/// Runs inline code as the REPL would, one process and one answer.
pub fn inline(code: &str) -> i32 {
    let mut engine = Engine::entry();
    engine.set_args(&[]);
    finish(engine.enter(code))
}

pub fn stdin() -> i32 {
    let mut bytes = Vec::new();
    if let Err(e) = std::io::stdin().read_to_end(&mut bytes) {
        complain!("error: cannot read standard input: {}", reason(&e));
        return 1;
    }
    match String::from_utf8(bytes) {
        Ok(code) => inline(&code),
        Err(_) => {
            complain!("error: standard input is not UTF-8 text");
            1
        }
    }
}

pub fn expand(path: &str) -> i32 {
    show(path, facts::expand)
}

pub fn needs(path: &str) -> i32 {
    show(path, facts::needs)
}

fn show(path: &str, ask: fn(&Path, &str) -> Result<String, String>) -> i32 {
    match source(path).map(|source| ask(Path::new(path), &source)) {
        Ok(Ok(text)) => {
            crate::out::print(&text);
            0
        }
        Ok(Err(message)) => {
            complain!("{message}");
            1
        }
        Err(status) => status,
    }
}
