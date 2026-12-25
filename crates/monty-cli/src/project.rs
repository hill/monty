//! The files a whole-project command looks at.

use std::path::{Path, PathBuf};

const IGNORED: &[&str] = &["build", "dist", "node_modules", "__pycache__"];

/// Every monty file under the working directory, in path order.
pub fn files() -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(Path::new(""), &mut found);
    found.sort();
    found
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let here = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    for entry in std::fs::read_dir(here).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let shown = name.to_string_lossy();
        if shown.starts_with('.') || IGNORED.contains(&shown.as_ref()) {
            continue;
        }
        let path = dir.join(&name);
        // The entry's own type, so a link back up the tree is not followed.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            walk(&path, found);
        } else if path.extension().is_some_and(|e| e == "mt") && path.is_file() {
            found.push(path);
        }
    }
}

/// Reads a source file, or says why it cannot.
pub fn read(path: &Path) -> Result<String, String> {
    std::fs::read(path)
        .map_err(|e| crate::out::reason(&e))
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "this file is not UTF-8 text".to_string()))
}
