//! Files in memory, for a test to provide.

use crate::native::NativeFn;
use crate::{Error, Result, Value};

/// It is written in monty so that it is a layer like any other.
pub const SOURCE: &str = r#"
native fn glob(pattern: str, paths: str[]) -> str[]
native fn bytes(text: str) -> num[]

fn text_of(held: Map[str, str], path: str) -> str {
  if not held.has(path) {
    fail("no such file: ${path}")
  }
  return held[path]
}

layer MemFs(held: Map[str, str]): Fs {
  fn read(path: str) -> str => text_of(held, path)
  fn read_bytes(path: str) -> num[] => bytes(text_of(held, path))
  fn write(path: str, text: str) -> nil {
    held[path] = text
  }
  fn exists(path: str) -> bool {
    let folder = if path.ends_with("/") { path } else { path + "/" }
    return held.has(path) or held.keys().any(fn(p: str) => p.starts_with(folder))
  }
  fn files(pattern: str) -> str[] => glob(pattern, held.keys())
}
"#;

pub const MATCH: glob::MatchOptions = glob::MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: true,
};

pub fn pattern(text: &str) -> Result<glob::Pattern> {
    glob::Pattern::new(text).map_err(|e| Error::new(format!("bad file pattern: {e}"), 0))
}

pub static NATIVES: &[(&str, NativeFn)] = &[
    ("glob", |_, a| {
        let p = pattern(a[0].as_str()?)?;
        let mut paths = a[1].to_values()?;
        paths.retain(|v| v.as_str().is_ok_and(|s| p.matches_with(s, MATCH)));
        paths.sort_by(|a, b| a.as_str().unwrap_or("").cmp(b.as_str().unwrap_or("")));
        Ok(Value::list(paths))
    }),
    ("bytes", |_, a| Ok(Value::nums(a[0].as_str()?.bytes().map(f64::from).collect()))),
];
