//! What the commands need of the machine. Nothing else in this crate runs a
//! program.

use std::path::{Path, PathBuf};

pub enum Stop {
    /// Rendered, with its line and hint.
    Error(String),
    Interrupted,
}

pub struct Case;

pub enum Cases {
    One,
    Each(Vec<Case>),
    /// Samples of a distribution, which are one test between them.
    Drawn(Vec<Case>),
}

pub struct Engine {
    _path: Option<PathBuf>,
}

const MISSING: &str = "error: this build has no machine to run a program on";

impl Engine {
    pub fn file(path: &Path) -> Self { Engine { _path: Some(path.into()) } }
    pub fn entry() -> Self { Engine { _path: None } }
    pub fn run(&mut self, _source: &str) -> Result<Option<String>, Stop> { Err(Stop::Error(MISSING.into())) }
    pub fn enter(&mut self, _source: &str) -> Result<Option<String>, Stop> { Err(Stop::Error(MISSING.into())) }
    pub fn captured<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (T, String) { (f(self), String::new()) }
    pub fn names(&self) -> Vec<String> { vec![] }
    pub fn members(&self, _owner: &str) -> Vec<String> { vec![] }
    pub fn load_tests(&mut self, _source: &str) -> Result<(), String> { Err(MISSING.into()) }
    pub fn cases(&mut self, _name: &str) -> Result<Cases, String> { Ok(Cases::One) }
    pub fn test(&mut self, _name: &str, _case: Option<&Case>) -> Result<(), String> { Err(MISSING.into()) }
    pub fn example(&mut self, _source: &str) -> Result<String, String> { Err(MISSING.into()) }
    pub fn seed(&mut self, _seed: u64) {}
    pub fn show(&self, _case: &Case) -> String { String::new() }
    pub fn smaller(&self, _case: &Case) -> Vec<Case> { vec![] }
}

pub fn interrupt() {}
