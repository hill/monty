//! The worker's half of the media models in a build with no processes. The
//! machine refuses `Model` before anything here is asked.

use crate::value::Json;
use crate::{Error, Result};
use std::path::PathBuf;

pub const SCRIPT: &str = "";

pub fn runtime() -> PathBuf {
    PathBuf::new()
}

pub fn installed() -> bool {
    false
}

pub fn named() -> Option<String> {
    None
}

pub fn abandon() {}

fn none<T>() -> Result<T> {
    Err(Error::new("there are no models here", 0))
}

pub fn request(_: &str, _: Json) -> Result<Json> {
    none()
}

pub fn about(_: &str) -> Result<Json> {
    none()
}
