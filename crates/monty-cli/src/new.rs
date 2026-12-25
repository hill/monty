//! `monty new`

use crate::out::{complain, reason, say};
use std::path::Path;

const APP: &str = include_str!("new/app.mt");
const CLI: &str = include_str!("new/cli.mt");
const LIB: &str = include_str!("new/lib.mt");
const LIB_MAIN: &str = include_str!("new/lib_main.mt");

pub fn run(name: &str, flags: &[&str]) -> i32 {
    let kind = match flags {
        [] => "--app",
        [kind] => kind,
        [first, second, ..] => {
            complain!("error: a project is {first} or {second}, not both");
            return 2;
        }
    };
    let dir = Path::new(name);
    let last = dir.file_name().unwrap_or_default().to_string_lossy();
    let fits = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    if !last.starts_with(char::is_alphabetic) || !last.chars().all(fits) {
        complain!("error: '{name}' cannot name a project\n  try: a letter, then letters, digits, - or _");
        return 2;
    }
    let files = match kind {
        "--cli" => vec![("main.mt", CLI)],
        "--lib" => vec![("lib.mt", LIB), ("main.mt", LIB_MAIN)],
        _ => vec![("main.mt", APP)],
    };
    if let Err(message) = write(dir, &files) {
        complain!("error: {message}");
        return 1;
    }
    for (file, _) in &files {
        say!("{}", dir.join(file).display());
    }
    0
}

fn write(dir: &Path, files: &[(&str, &str)]) -> Result<(), String> {
    let shown = dir.display();
    if dir.exists() {
        let mut entries = std::fs::read_dir(dir).map_err(|e| format!("cannot write to '{shown}': {}", reason(&e)))?;
        if entries.next().is_some() {
            return Err(format!("'{shown}' is there already"));
        }
    }
    let done = std::fs::create_dir_all(dir)
        .and_then(|()| files.iter().try_for_each(|(name, text)| std::fs::write(dir.join(name), text)));
    done.map_err(|e| format!("cannot write to '{shown}': {}", reason(&e)))
}
