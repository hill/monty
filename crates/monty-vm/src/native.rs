//! The boundary a package written in Rust sits behind.

use crate::value::{Dist, DistSamples};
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
    /// The next element of a stream, or None at its end.
    fn next(&mut self, _stream: &Value) -> Result<Option<Value>> {
        Err(crate::Error::new("this host has no streams", 0))
    }
    /// Calls an operation of a host service such as `Fs`, answered by whatever
    /// the program provided. A native that uses it is listed in
    /// `Package::through`.
    fn op(&mut self, _service: &str, _op: &str, _args: &[Value]) -> Result<Value> {
        Err(crate::Error::new("this host has no services", 0))
    }
    /// Whether the program answers a host service with a layer of its own. A
    /// native that can do more with the real thing than an operation offers,
    /// such as reading a file a piece at a time, asks this first.
    fn provided(&self, _service: &str) -> bool {
        false
    }
    /// A distribution's samples, drawn now if nothing has used them yet.
    /// Never `DistSamples::Later`.
    fn draw(&mut self, d: &Dist) -> DistSamples {
        match &d.samples {
            DistSamples::Later(later) => {
                let n = self.samples();
                later.done.get_or_init(|| later.sampler.draw(n, &mut || self.random())).clone()
            }
            drawn => drawn.clone(),
        }
    }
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
    /// The natives that declare `needs` and reach the service through
    /// `Host::op`. Any other stops when the program provides that service.
    pub through: &'static [&'static str],
}
