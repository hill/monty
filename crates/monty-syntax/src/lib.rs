//! Source text to syntax tree. Nothing here knows what a program means.

pub mod ast;
pub mod error;
pub mod lexer;
pub mod parser;

pub use error::{Error, Result};
pub use parser::parse;
