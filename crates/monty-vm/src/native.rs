//! The boundary a package written in Rust sits behind.

use crate::trace::{Block, Func1, Func2, Rule, Traced};
use crate::value::{Col, Dist, DistSamples, Family};
use crate::{Error, Result, Value};
use monty_syntax::ast::BinOp;
use std::rc::Rc;
use std::sync::Arc;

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
    /// A function of one number, or of two, over whatever holds them, which is
    /// a number, a column or a distribution. This is the native half of a
    /// parameter bounded `numeric`.
    fn each(&mut self, args: &[Value], f: &mut dyn FnMut(f64, f64) -> Result<f64>) -> Result<Value> {
        self.each_by(args, None, f)
    }
    /// [`Host::each`] with the rule a recording writes down for the function.
    /// Without one a function that uses it has no tape.
    fn each_by(
        &mut self,
        args: &[Value],
        _rule: Option<Rule>,
        f: &mut dyn FnMut(f64, f64) -> Result<f64>,
    ) -> Result<Value> {
        columns_or_numbers(args, f)
    }
    /// Runs a function once and writes down what it did to its numbers, with
    /// `at` for their values. `args` makes the function's arguments out of the
    /// values that stand for them. None when it did something a tape cannot
    /// hold, and then the function has to be called. See `trace`.
    fn trace(&mut self, _f: &Value, _at: &[f64], _args: &mut dyn FnMut(&[Value]) -> Vec<Value>) -> Option<Traced> {
        None
    }
    /// Whether a function is being recorded. A native that a tape can hold
    /// then takes a `Value::Sym` for a number, and answers through `apply1`,
    /// `apply2` or `apply_block`.
    fn tracing(&self) -> bool {
        false
    }
    /// What a number is worth on the recording under way.
    fn known(&mut self, v: &Value) -> Result<f64> {
        v.as_num()
    }
    fn apply1(&mut self, _f: &'static Func1, _a: &Value) -> Result<Value> {
        Err(Error::new("nothing is being recorded", 0))
    }
    fn apply2(&mut self, _f: &'static Func2, _a: &Value, _b: &Value) -> Result<Value> {
        Err(Error::new("nothing is being recorded", 0))
    }
    fn apply_block(&mut self, _f: Arc<dyn Block>, _args: &[Value], _outs: usize) -> Result<Vec<Value>> {
        Err(Error::new("nothing is being recorded", 0))
    }
    /// A comparison the function being recorded depends on.
    fn compare(&mut self, _op: BinOp, _a: &Value, _b: &Value) -> Result<bool> {
        Err(Error::new("nothing is being recorded", 0))
    }
    /// A distribution of a package's own family.
    fn law(&mut self, _family: &'static dyn Family, _params: &[Value]) -> Result<Value> {
        Err(Error::new("this host makes no distributions", 0))
    }
}

/// [`Host::each`] where nothing is a distribution.
pub fn columns_or_numbers(args: &[Value], f: &mut dyn FnMut(f64, f64) -> Result<f64>) -> Result<Value> {
    let lengths: Vec<usize> = args.iter().filter_map(|a| if let Value::Col(c) = a { Some(c.len()) } else { None }).collect();
    let second = args.get(1).unwrap_or(&Value::Num(0.0));
    let Some(n) = lengths.first() else { return f(args[0].as_num()?, second.as_num()?).map(Value::Num) };
    if let Some(m) = lengths.iter().find(|m| *m != n) {
        return Err(Error::new(format!("the columns differ in length, {n} and {m}"), 0));
    }
    let side = |v: &Value| if let Value::Col(_) = v { v.to_nums() } else { Ok(vec![v.as_num()?; *n]) };
    let (xs, ys) = (side(&args[0])?, side(second)?);
    let out = xs.iter().zip(&ys).map(|(x, y)| f(*x, *y)).collect::<Result<Vec<_>>>()?;
    Ok(Value::Col(Rc::new(Col::Num(Rc::new(out)))))
}

/// The same over values that need not be plain numbers, as in a recording.
pub(crate) fn over_columns(args: &[Value], f: &mut dyn FnMut(&Value, &Value) -> Result<Value>) -> Result<Value> {
    let zero = Value::Num(0.0);
    let second = args.get(1).unwrap_or(&zero);
    let length = |v: &Value| if let Value::Col(c) = v { Some(c.len()) } else { None };
    let n = match (length(&args[0]), length(second)) {
        (None, None) => return f(&args[0], second),
        (Some(n), Some(m)) if n != m => {
            return Err(Error::new(format!("the columns differ in length, {n} and {m}"), 0));
        }
        (n, m) => n.or(m).unwrap_or(0),
    };
    let at = |v: &Value, i: usize| if let Value::Col(c) = v { c.at(i) } else { v.clone() };
    let out = (0..n).map(|i| f(&at(&args[0], i), &at(second, i))).collect::<Result<Vec<_>>>()?;
    Ok(Value::Col(Rc::new(Col::from(out))))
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
