//! Monty in a browser. The page calls plain exports and answers four imports,
//! which `www/src/lib/machine.mjs` does.
#![cfg(target_arch = "wasm32")]

mod notebook;

mod repl {
    pub const SOFT_KEYWORDS: &[&str] = &["service", "layer", "provide", "needs"];
}

use monty_vm::{Error, Outside, Program, Stop};
use notebook::book::Output;
use notebook::bundle::Artifact;
use notebook::html::Page;
use serde_json::{json, Value as Json};
use std::cell::RefCell;

mod page {
    #[link(wasm_import_module = "page")]
    extern "C" {
        pub fn now() -> f64;
        pub fn sleep(seconds: f64);
        pub fn random(at: *mut u8, length: usize);
        pub fn print(at: *const u8, length: usize);
        pub fn broke(at: *const u8, length: usize);
    }
}

thread_local! {
    static PROGRAM: RefCell<Option<Program>> = const { RefCell::new(None) };
    /// The last answer, which the page reads before it calls again.
    static ANSWER: RefCell<String> = const { RefCell::new(String::new()) };
}

#[no_mangle]
pub extern "C" fn start(seed: u32) {
    // A panic ends the instance, and the page can only say why if it is told
    // before that.
    std::panic::set_hook(Box::new(|why| {
        let text = why.to_string();
        // SAFETY: the page copies the bytes before it returns.
        unsafe { page::broke(text.as_ptr(), text.len()) }
    }));
    // SAFETY: each import touches only the bytes it is given.
    monty_vm::embed(Outside {
        now: || unsafe { page::now() },
        sleep: |s| unsafe { page::sleep(s) },
        random: |b| unsafe { page::random(b.as_mut_ptr(), b.len()) },
        print: |t| unsafe { page::print(t.as_ptr(), t.len()) },
    });
    let mut program = Program::new(None, monty_std::PACKAGES);
    program.seed(u64::from(seed));
    PROGRAM.set(Some(program));
}

/// Room for `length` bytes, which `enter` takes back.
#[no_mangle]
pub extern "C" fn room(length: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; length].into_boxed_slice()).cast()
}

/// Runs an entry and gives the length of the answer, which `answer` points at.
///
/// # Safety
/// `at` came from `room(length)`, and this is its only use.
#[no_mangle]
pub unsafe extern "C" fn enter(at: *mut u8, length: usize) -> usize {
    let bytes = Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, length));
    let source = String::from_utf8_lossy(&bytes);
    let out = PROGRAM.with_borrow_mut(|p| p.as_mut().map_or(Json::Null, |p| run(p, &source))).to_string();
    ANSWER.replace(out);
    ANSWER.with_borrow(String::len)
}

#[no_mangle]
pub extern "C" fn answer() -> *const u8 {
    ANSWER.with_borrow(|a| a.as_ptr())
}

fn run(program: &mut Program, source: &str) -> Json {
    match program.enter(source) {
        Ok(None) => json!({}),
        Ok(Some(value)) => {
            let shown = program.machine().show(&value);
            // A value with only text reads as the command line shows it.
            let html = shown.rich.is_some().then(|| Page { urls: &held, live: false }.output(&Output::Value(shown)));
            json!({"text": program.present(&value), "html": html})
        }
        Err(Stop::Interrupted) => json!({"errors": [{"message": "interrupted"}]}),
        Err(Stop::Error(Error { message, line, hint, .. })) => {
            json!({"errors": [{"message": message, "line": (line > 0).then_some(line), "hint": hint}]})
        }
        Err(Stop::Check(diags)) => {
            let one = |d: &monty_check::Diag| json!({"message": d.message, "line": d.line, "col": d.col, "hint": d.hint});
            json!({"errors": diags.iter().map(one).collect::<Vec<_>>()})
        }
    }
}

/// A picture inside the page itself.
fn held(artifact: &Artifact) -> String {
    let Artifact::Bytes(bytes, mime) = artifact else { return String::new() };
    format!("data:{mime};base64,{}", base64(bytes))
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let n = part.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        for i in 0..4 {
            out.push(if i <= part.len() { LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}
