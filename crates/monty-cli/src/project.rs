//! The files a whole-project command looks at.

use crate::out::{complain, reason};
use std::path::{Path, PathBuf};

const IGNORED: &[&str] = &["build", "dist", "node_modules", "__pycache__"];

/// Every monty file under the paths, in path order, or under the working
/// directory when there are none. A file named outright counts whatever it is
/// called. Failing that, says why and gives the exit status.
pub fn files(paths: &[String]) -> Result<Vec<PathBuf>, i32> {
    let mut found = Vec::new();
    if paths.is_empty() {
        walk(Path::new(""), &mut found);
    }
    for name in paths {
        // Without the leading dot a path reads the same however it was named.
        let path = Path::new(name);
        let path = path.strip_prefix(".").unwrap_or(path);
        match std::fs::metadata(name) {
            Ok(m) if m.is_dir() => walk(path, &mut found),
            Ok(_) => found.push(path.to_path_buf()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                complain!("error: no such file or directory '{name}'");
                return Err(1);
            }
            Err(e) => {
                complain!("error: cannot read '{name}': {}", reason(&e));
                return Err(1);
            }
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

/// Every monty file below a folder.
pub fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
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
        .map_err(|e| reason(&e))
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "this file is not UTF-8 text".to_string()))
}
