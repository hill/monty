//! The boundary a package written in Rust sits behind.

use crate::{Result, Value};

/// What a native function may ask of the machine that called it.
pub trait Host {
    /// Calls a monty function value.
    fn call(&mut self, f: &Value, args: &[Value]) -> Result<Value>;
    /// A number in [0, 1) from the program's seeded generator.
    fn random(&mut self) -> f64;
    /// How many samples a distribution carries in this process.
    fn samples(&self) -> usize;
    /// Writes to the program's standard output.
    fn print(&mut self, text: &str);
}

/// Arguments arrive in declaration order with defaults filled in, already
/// checked against the `native fn` line that declares the function.
pub type NativeFn = fn(&mut dyn Host, &[Value]) -> Result<Value>;

/// A package that ships inside the binary: monty source, and the functions
/// its `native fn` lines name.
pub struct Package {
    pub name: &'static str,
    pub source: &'static str,
    pub natives: &'static [(&'static str, NativeFn)],
}
