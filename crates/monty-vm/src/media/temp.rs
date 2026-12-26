//! Files that go when nobody needs them.

use crate::host::reason;
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A path in the temporary folder that nothing else has.
pub fn path(ending: &str) -> PathBuf {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    std::env::temp_dir().join(format!("monty-{}-{now}-{n}{ending}", std::process::id()))
}

/// A file that is deleted with this value.
pub struct Temp(PathBuf);

impl Temp {
    /// Somewhere for another program to write.
    pub fn empty(ending: &str) -> Temp {
        Temp(path(ending))
    }

    pub fn holding(bytes: &[u8], ending: &str) -> Result<Temp> {
        let temp = Temp::empty(ending);
        match std::fs::write(&temp.0, bytes) {
            Ok(()) => Ok(temp),
            Err(e) => Err(Error::new(format!("cannot write {}: {}", temp.0.display(), reason(&e)), 0)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
