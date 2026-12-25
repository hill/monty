//! Values, and the machine that runs a checked program.

pub mod native;
pub mod value;

pub use monty_syntax::{Error, Result};
pub use value::Value;
