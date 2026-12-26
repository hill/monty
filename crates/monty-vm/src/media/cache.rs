//! Answers a model has given, each in a file named by everything the answer
//! depended on.

use crate::host::expand;
use crate::value::Json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// `input` is a hash of the content the model read, so a copy of a file under
/// another name finds the same answer and an edited file does not.
pub fn key(model: &str, op: &str, input: &str, request: &Json) -> String {
    // The name of the format, so that a later one can be told apart.
    let blob = serde_json::json!(["monty-1", model, op, input, request]).to_string();
    hash(blob.as_bytes())
}

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn place(key: &str) -> PathBuf {
    let root = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map_or_else(|| expand("~/.cache"), PathBuf::from);
    root.join("monty/results").join(&key[..2]).join(format!("{key}.json"))
}

pub fn get(key: &str) -> Option<Json> {
    serde_json::from_slice(&std::fs::read(place(key)).ok()?).ok()
}

/// An answer that cannot be kept is still an answer, so a full disk or a
/// folder nobody may write to stops nothing.
pub fn put(key: &str, value: &Json) {
    let at = place(key);
    let Some(folder) = at.parent() else { return };
    // Two programs may write one answer at once. A reader sees a whole file or
    // none, because a rename is one step.
    let draft = folder.join(super::temp::path(".json").file_name().unwrap_or_default());
    let kept = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&draft, value.to_string()))
        .and_then(|()| std::fs::rename(&draft, &at));
    if kept.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
}
