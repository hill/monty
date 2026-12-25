//! Source text to syntax tree. Nothing here knows what a program means.

pub mod ast;
pub mod cells;
pub mod error;
pub mod format;
pub mod lexer;
pub mod parser;

pub use error::{Error, Result};
pub use format::format_source;
pub use parser::{parse, parse_from};
