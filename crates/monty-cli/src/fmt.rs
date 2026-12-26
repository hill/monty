//! `monty fmt`

use crate::out::{complain, reason, say};
use crate::project;
use std::path::Path;

pub fn run(paths: &[String], check_only: bool) -> i32 {
    let files = match project::files(paths) {
        Ok(files) => files,
        Err(status) => return status,
    };
    let mut changed = Vec::new();
    // Every file has to format before any is written, so a mistake in one
    // never leaves a project half done.
    for path in files {
        let result = project::read(&path)
            .and_then(|source| Ok((monty_syntax::format_source(&source).map_err(|e| e.to_string())?, source)));
        match result {
            Ok((formatted, source)) if formatted != source => changed.push((path, formatted)),
            Ok(_) => {}
            Err(message) => {
                complain!("{}: {message}", path.display());
                return 1;
            }
        }
    }
    for (path, formatted) in &changed {
        if !check_only {
            if let Err(e) = replace(path, formatted) {
                complain!("{}: {}", path.display(), reason(&e));
                return 1;
            }
        }
        say!("{}", path.display());
    }
    i32::from(check_only && !changed.is_empty())
}

/// Writes beside the file and swaps, so a kill never tears a source file.
pub fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let path = path.canonicalize()?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let beside = path.with_file_name(format!(".{name}.{}", std::process::id()));
    let done = std::fs::write(&beside, text)
        .and_then(|()| std::fs::set_permissions(&beside, std::fs::metadata(&path)?.permissions()))
        .and_then(|()| std::fs::rename(&beside, &path));
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}
