//! Writing down what a function does to its numbers.
//!
//! A fit calls one function many thousand times. The machine can run it once
//! with a `Value::Sym` in place of each number that will change, and keep every
//! operation on one as a step of a `Tape`. The tape then answers for the
//! function, with derivatives, on any thread and without the machine.
//!
//! A tape holds only the way the function went. Where it branched on a number
//! the tape has a `Check`, and numbers that would have gone the other way are a
//! `Miss`, which asks for another tape. A function that does anything a tape
//! cannot hold, such as printing or writing to a list from outside, has no
//! tape at all, and its caller calls it in the ordinary way.

use crate::cycle::address;
use crate::machine::Machine;
use crate::ops::rem;
use crate::text;
use crate::value::{Object, Sampler};
use crate::{Error, Result, Value};
pub use monty_syntax::ast::BinOp;
use rustc_hash::{FxHashMap, FxHashSet};
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// A number the tape will be given or will work out.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sym {
    /// Which recording it belongs to. A function traced inside another, as the
    /// slope of a differential equation is, sees the numbers of both.
    level: u16,
    at: u32,
}

/// A function of one number. The slope is given the number and the answer.
pub struct Func1 {
    pub name: &'static str,
    pub value: fn(f64) -> f64,
    pub slope: fn(f64, f64) -> f64,
}

/// A function of two numbers, with the slope along each.
pub struct Func2 {
    pub name: &'static str,
    pub value: fn(f64, f64) -> f64,
    pub slopes: fn(f64, f64, f64) -> (f64, f64),
}

/// What a recording writes down for a function of numbers.
#[derive(Clone, Copy)]
pub enum Rule {
    One(&'static Func1),
    Two(&'static Func2),
}

/// The tape cannot answer for these numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Miss;

/// A step with many answers, such as the solution of a differential equation.
pub trait Block: Send + Sync {
    fn value(&self, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Miss>;
    /// The answers, with the slope of answer i along input j at
    /// `slopes[i * x.len() + j]`.
    fn slopes(&self, x: &[f64], out: &mut [f64], slopes: &mut [f64]) -> std::result::Result<(), Miss>;
}

/// The numbers a step works on count from the first input. Each step adds one
/// to the end, but for `Check`, which adds none, and `Block`, which adds as
/// many as it has answers.
#[derive(Clone)]
pub enum Step {
    Const(f64),
    /// An input the function found around it, as against one it was given.
    Around(u32),
    Add(u32, u32),
    Sub(u32, u32),
    Mul(u32, u32),
    Div(u32, u32),
    Neg(u32),
    One(&'static Func1, u32),
    Two(&'static Func2, u32, u32),
    Sum(Box<[u32]>),
    Check { op: BinOp, a: u32, b: u32, held: bool },
    Block { f: Arc<dyn Block>, args: Box<[u32]>, outs: u32 },
}

impl Step {
    fn width(&self) -> u32 {
        match self {
            Step::Check { .. } => 0,
            Step::Block { outs, .. } => *outs,
            _ => 1,
        }
    }

    fn each(&mut self, mut f: impl FnMut(&mut u32)) {
        match self {
            Step::Const(_) | Step::Around(_) => {}
            Step::Add(a, b) | Step::Sub(a, b) | Step::Mul(a, b) | Step::Div(a, b) | Step::Two(_, a, b)
            | Step::Check { a, b, .. } => {
                f(a);
                f(b);
            }
            Step::Neg(a) | Step::One(_, a) => f(a),
            Step::Sum(args) | Step::Block { args, .. } => args.iter_mut().for_each(f),
        }
    }
}

/// The steps of a function along one way through it.
pub struct Tape {
    /// How many numbers the function was given.
    pub given: usize,
    /// How many it found around it. Each has a `Step::Around`.
    pub around: usize,
    pub steps: Vec<Step>,
    /// Where the answers are.
    pub outs: Vec<u32>,
    /// How many numbers there are in all.
    pub size: usize,
}

pub fn holds(op: BinOp, a: f64, b: f64) -> bool {
    match op {
        BinOp::Lt => a < b,
        BinOp::Le => a <= b,
        BinOp::Gt => a > b,
        BinOp::Ge => a >= b,
        BinOp::Eq => a == b,
        _ => a != b,
    }
}

pub static POW: Func2 = Func2 {
    name: "**",
    value: |x, y| if y == 2.0 { x * x } else { x.powf(y) },
    slopes: |x, y, v| {
        let along_x = if y == 0.0 { 0.0 } else { y * x.powf(y - 1.0) };
        (along_x, if x > 0.0 { v * x.ln() } else { 0.0 })
    },
};
static REM: Func2 = Func2 { name: "%", value: |x, y| rem(x, y), slopes: |x, y, _| (1.0, -(x / y).floor()) };
static MIN: Func2 =
    Func2 { name: "min", value: |x, y| if y < x { y } else { x }, slopes: |x, y, _| if y < x { (0.0, 1.0) } else { (1.0, 0.0) } };
static MAX: Func2 =
    Func2 { name: "max", value: |x, y| if y > x { y } else { x }, slopes: |x, y, _| if y > x { (0.0, 1.0) } else { (1.0, 0.0) } };
static ABS: Func1 = Func1 { name: "abs", value: f64::abs, slope: |x, _| if x < 0.0 { -1.0 } else { 1.0 } };
static FLOOR: Func1 = Func1 { name: "floor", value: f64::floor, slope: |_, _| 0.0 };
static ROUND: Func1 = Func1 { name: "round", value: f64::round_ties_even, slope: |_, _| 0.0 };

/// Longer than this and the function is better called than recorded.
const LONGEST: usize = 4_000_000;

thread_local! {
    /// Something looked inside a `Sym`, or did what no tape can repeat.
    static SPOILT: Cell<bool> = const { Cell::new(false) };
}

/// Marks the recording under way as one that cannot be used.
#[cold]
pub(crate) fn spoil() {
    SPOILT.set(true);
}

#[cold]
pub(crate) fn untraceable<T>() -> Result<T> {
    spoil();
    Err(Error::new("this has no tape", 0))
}

struct Level {
    steps: Vec<Step>,
    vals: Vec<f64>,
    given: usize,
    around: Vec<Sym>,
    /// Where a step that has been taken already left its answer.
    seen: FxHashMap<(u8, u64, u64), u32>,
    root: Value,
    /// Where everything the function can reach from outside itself lives.
    /// Changing any of it is an effect. Worked out when it is first asked for.
    outside: Option<FxHashSet<usize>>,
}

#[derive(Default)]
pub(crate) struct Tracing {
    levels: Vec<Level>,
}

/// A finished recording.
pub struct Traced {
    level: u16,
    steps: Vec<Step>,
    vals: Vec<f64>,
    given: usize,
    /// The numbers of the recording around this one that the function used, as
    /// values to hand to `Host::apply_block` after the ones it was given.
    pub around: Vec<Value>,
    /// What the function gave back, with a `Sym` for each number that depends
    /// on the inputs.
    pub answer: Value,
}

impl Traced {
    /// Where a number of the answer is on the tape.
    pub fn place(&mut self, v: &Value) -> Result<u32> {
        match v {
            Value::Sym(s) if s.level == self.level => Ok(s.at),
            // An answer that is one of the outer numbers untouched.
            Value::Sym(s) => match self.around.iter().position(|a| matches!(a, Value::Sym(o) if o == s)) {
                Some(j) => {
                    self.steps.push(Step::Around(j as u32));
                    self.vals.push(f64::NAN);
                    Ok(self.vals.len() as u32 - 1)
                }
                None => {
                    self.around.push(v.clone());
                    self.steps.push(Step::Around(self.around.len() as u32 - 1));
                    self.vals.push(f64::NAN);
                    Ok(self.vals.len() as u32 - 1)
                }
            },
            Value::Num(n) => {
                self.steps.push(Step::Const(*n));
                self.vals.push(*n);
                Ok(self.vals.len() as u32 - 1)
            }
            _ => Err(Error::new("expected a number", 0)),
        }
    }

    /// The tape that gives these answers, without the steps that none of them
    /// needs. A check stays, and what it needs with it.
    pub fn finish(self, outs: &[u32]) -> Tape {
        let mut wanted = vec![false; self.vals.len()];
        outs.iter().for_each(|o| wanted[*o as usize] = true);
        let mut end = self.vals.len();
        let mut keep = vec![false; self.steps.len()];
        let mut steps = self.steps;
        for (i, step) in steps.iter_mut().enumerate().rev() {
            let width = step.width() as usize;
            end -= width;
            // What divides by zero stops the program, whoever reads it.
            keep[i] = matches!(step, Step::Check { .. } | Step::Div(..)) || wanted[end..end + width].contains(&true);
            if keep[i] {
                step.each(|a| wanted[*a as usize] = true);
            }
        }
        let mut place: Vec<u32> = (0..self.given as u32).collect();
        let mut kept = Vec::with_capacity(steps.len());
        let mut size = self.given as u32;
        for (mut step, keep) in steps.into_iter().zip(keep) {
            let width = step.width();
            place.extend((0..width).map(|k| size + k));
            if keep {
                step.each(|a| *a = place[*a as usize]);
                kept.push(step);
                size += width;
            }
        }
        Tape {
            given: self.given,
            around: self.around.len(),
            steps: kept,
            outs: outs.iter().map(|o| place[*o as usize]).collect(),
            size: size as usize,
        }
    }
}

/// A distribution whose parameters are on the tape, so it cannot be drawn.
/// Only its density can be asked for.
pub struct Law {
    pub sampler: Sampler,
    pub params: Vec<Value>,
}

impl Object for Law {
    fn type_name(&self) -> &str {
        "Dist"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Machine {
    /// Runs a function once on numbers that a tape can stand for. None when it
    /// has no tape, and then nothing it did has reached the program.
    pub(crate) fn write_down(
        &mut self,
        f: &Value,
        at: &[f64],
        args: &mut dyn FnMut(&[Value]) -> Vec<Value>,
    ) -> Option<Traced> {
        let outer = self.tracing.take();
        let mut tracing = match outer {
            Some(t) => t,
            None => {
                SPOILT.set(false);
                Box::default()
            }
        };
        let level = tracing.levels.len() as u16;
        tracing.levels.push(Level {
            steps: vec![],
            vals: at.to_vec(),
            given: at.len(),
            around: vec![],
            seen: FxHashMap::default(),
            root: f.clone(),
            outside: None,
        });
        self.tracing = Some(tracing);
        let given: Vec<Value> = (0..at.len() as u32).map(|at| Value::Sym(Sym { level, at })).collect();
        let answer = self.call_value(f, &args(&given));
        let mut tracing = self.tracing.take()?;
        let done = tracing.levels.pop()?;
        if !tracing.levels.is_empty() {
            self.tracing = Some(tracing);
        }
        let answer = answer.ok().filter(|_| !SPOILT.get())?;
        let around = done.around.into_iter().map(Value::Sym).collect();
        Some(Traced { level, steps: done.steps, vals: done.vals, given: done.given, around, answer })
    }

    fn level(&mut self) -> Result<&mut Level> {
        match self.tracing.as_mut().and_then(|t| t.levels.last_mut()) {
            Some(l) if l.steps.len() < LONGEST => Ok(l),
            _ => untraceable(),
        }
    }

    /// Where a number is on the newest tape.
    fn place(&mut self, v: &Value) -> Result<u32> {
        match v {
            Value::Num(n) => {
                let l = self.level()?;
                Ok(l.keep((0, n.to_bits(), 0), *n, |_| Step::Const(*n)))
            }
            Value::Sym(s) => {
                let here = self.tracing.as_ref().map_or(0, |t| t.levels.len()) as u16 - 1;
                if s.level == here {
                    return Ok(s.at);
                }
                let known = self.tracing.as_ref().and_then(|t| t.levels.get(s.level as usize));
                // One that outlived its own recording.
                let Some(v) = known.and_then(|l| l.vals.get(s.at as usize)).copied() else { return untraceable() };
                let l = self.level()?;
                let key = (1, u64::from(s.level), u64::from(s.at));
                Ok(l.keep(key, v, |l| {
                    l.around.push(*s);
                    Step::Around(l.around.len() as u32 - 1)
                }))
            }
            _ => untraceable(),
        }
    }

    pub(crate) fn trace_known(&mut self, v: &Value) -> Result<f64> {
        let Value::Sym(s) = v else { return v.as_num() };
        let level = self.tracing.as_ref().and_then(|t| t.levels.get(s.level as usize));
        level.and_then(|l| l.vals.get(s.at as usize)).copied().map_or_else(untraceable, Ok)
    }

    fn sym(&self, at: u32) -> Value {
        Value::Sym(Sym { level: self.tracing.as_ref().map_or(0, |t| t.levels.len()) as u16 - 1, at })
    }

    /// The value a number has on the newest tape.
    fn known(&mut self, at: u32) -> Result<f64> {
        Ok(self.level()?.vals[at as usize])
    }

    /// An operator with a `Sym` on either side.
    #[cold]
    pub(crate) fn trace_binary(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        let whole = |v: &Value| matches!(v, Value::Num(_) | Value::Sym(_));
        if !(whole(a) && whole(b)) {
            return untraceable();
        }
        let (i, j) = (self.place(a)?, self.place(b)?);
        let (x, y) = (self.known(i)?, self.known(j)?);
        let l = self.level()?;
        // Adding and multiplying give the same either way round.
        let (low, high) = (u64::from(i.min(j)), u64::from(i.max(j)));
        let key = |kind: u8| (kind, u64::from(i), u64::from(j));
        let at = match op {
            BinOp::Add => l.keep((2, low, high), x + y, |_| Step::Add(i, j)),
            BinOp::Sub => l.keep(key(3), x - y, |_| Step::Sub(i, j)),
            BinOp::Mul => l.keep((4, low, high), x * y, |_| Step::Mul(i, j)),
            BinOp::Div if y != 0.0 => l.keep(key(5), x / y, |_| Step::Div(i, j)),
            BinOp::Rem if y != 0.0 => return self.trace_two(&REM, a, b),
            BinOp::Pow => return self.trace_two(&POW, a, b),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne => {
                let held = holds(op, x, y);
                l.steps.push(Step::Check { op, a: i, b: j, held });
                return Ok(Value::Bool(held));
            }
            _ => return untraceable(),
        };
        Ok(self.sym(at))
    }

    pub(crate) fn trace_negate(&mut self, a: &Value) -> Result<Value> {
        let i = self.place(a)?;
        let x = self.known(i)?;
        let at = self.level()?.keep((6, u64::from(i), 0), -x, |_| Step::Neg(i));
        Ok(self.sym(at))
    }

    pub(crate) fn trace_one(&mut self, f: &'static Func1, a: &Value) -> Result<Value> {
        let i = self.place(a)?;
        let v = (f.value)(self.known(i)?);
        if !v.is_finite() {
            return untraceable();
        }
        let key = (7, f as *const Func1 as u64, u64::from(i));
        let at = self.level()?.keep(key, v, |_| Step::One(f, i));
        Ok(self.sym(at))
    }

    pub(crate) fn trace_two(&mut self, f: &'static Func2, a: &Value, b: &Value) -> Result<Value> {
        let (i, j) = (self.place(a)?, self.place(b)?);
        let v = (f.value)(self.known(i)?, self.known(j)?);
        if !v.is_finite() {
            return untraceable();
        }
        let l = self.level()?;
        l.steps.push(Step::Two(f, i, j));
        l.vals.push(v);
        let at = l.vals.len() as u32 - 1;
        Ok(self.sym(at))
    }

    pub(crate) fn trace_sum(&mut self, items: &[Value]) -> Result<Value> {
        let args = items.iter().map(|v| self.place(v)).collect::<Result<Box<[u32]>>>()?;
        let l = self.level()?;
        let v = text::sum(args.iter().map(|a| l.vals[*a as usize]));
        l.steps.push(Step::Sum(args));
        l.vals.push(v);
        let at = l.vals.len() as u32 - 1;
        Ok(self.sym(at))
    }

    pub(crate) fn trace_extreme(&mut self, items: &[Value], least: bool) -> Result<Value> {
        let f = if least { &MIN } else { &MAX };
        let mut best = items[0].clone();
        for v in &items[1..] {
            best = self.trace_two(f, &best, v)?;
        }
        Ok(best)
    }

    /// The rounding builtins and `abs`, by name.
    pub(crate) fn trace_each(&mut self, name: &str, a: &Value) -> Result<Value> {
        let f = match name {
            "abs" => &ABS,
            "floor" => &FLOOR,
            "round" => &ROUND,
            _ => return untraceable(),
        };
        self.trace_one(f, a)
    }

    pub(crate) fn trace_block(&mut self, f: Arc<dyn Block>, args: &[Value], outs: usize) -> Result<Vec<Value>> {
        let args = args.iter().map(|v| self.place(v)).collect::<Result<Box<[u32]>>>()?;
        let l = self.level()?;
        let x: Vec<f64> = args.iter().map(|a| l.vals[*a as usize]).collect();
        let mut found = vec![0.0; outs];
        if f.value(&x, &mut found).is_err() {
            return untraceable();
        }
        let first = l.vals.len() as u32;
        l.vals.extend(found);
        l.steps.push(Step::Block { f, args, outs: outs as u32 });
        Ok((first..first + outs as u32).map(|at| self.sym(at)).collect())
    }

    /// A distribution with a parameter on the tape. `checks` are the
    /// comparisons its parameters have to pass.
    pub(crate) fn trace_law(&mut self, sampler: Sampler, params: &[Value], checks: &[(usize, BinOp, f64)]) -> Result<Value> {
        for (i, op, bound) in checks {
            if !matches!(self.trace_binary(*op, &params[*i], &Value::Num(*bound))?, Value::Bool(true)) {
                return untraceable();
            }
        }
        Ok(Value::object(Law { sampler, params: params.to_vec() }))
    }

    /// Notes a change to something that can be changed in place. One that the
    /// function did not make itself is an effect.
    #[cold]
    pub(crate) fn trace_change(&mut self, v: &Value) {
        let Some(at) = address(v) else { return };
        let Some(t) = self.tracing.as_mut() else { return };
        for l in &mut t.levels {
            let root = &l.root;
            if l.outside.get_or_insert_with(|| reachable(root)).contains(&at) {
                spoil();
            }
        }
    }
}

impl Level {
    /// The place of a step's answer, taking the step if nobody has before.
    fn keep(&mut self, key: (u8, u64, u64), v: f64, step: impl FnOnce(&mut Level) -> Step) -> u32 {
        if let Some(at) = self.seen.get(&key) {
            return *at;
        }
        let step = step(self);
        self.steps.push(step);
        self.vals.push(v);
        let at = self.vals.len() as u32 - 1;
        self.seen.insert(key, at);
        at
    }
}

/// Where everything that can be changed in place and that a value leads to
/// lives.
fn reachable(root: &Value) -> FxHashSet<usize> {
    let mut seen = FxHashSet::default();
    let mut modules = FxHashSet::default();
    let mut left = vec![root.clone()];
    while let Some(v) = left.pop() {
        if let Some(at) = address(&v) {
            if !seen.insert(at) {
                continue;
            }
        }
        match &v {
            Value::List(l) => {
                if let crate::value::List::Any(items) = &*l.borrow() {
                    left.extend(items.iter().cloned());
                }
            }
            Value::Tuple(t) => left.extend(t.iter().cloned()),
            Value::Record(r) => left.extend(r.values.borrow().iter().cloned()),
            Value::Map(m) => left.extend(m.borrow().values().cloned()),
            Value::Table(t) => {
                for c in &t.borrow().cols {
                    if let crate::value::Col::Any(items) = c {
                        left.extend(items.iter().cloned());
                    }
                }
            }
            Value::Cell(c) => left.push(c.borrow().clone()),
            Value::Fn(f) => {
                if !seen.insert(Rc::as_ptr(f) as usize) {
                    continue;
                }
                left.extend(f.captured.iter().cloned());
                let mut protos = vec![f.proto.clone()];
                while let Some(p) = protos.pop() {
                    if modules.insert(Rc::as_ptr(&p.module) as usize) {
                        left.extend(p.module.all());
                    }
                    for (g, _) in &p.module_fns {
                        if modules.insert(Rc::as_ptr(g) as usize) {
                            left.extend(g.all());
                        }
                    }
                    protos.extend(p.protos.iter().cloned());
                }
            }
            Value::Object(o) => {
                if let Some(m) = o.as_any().downcast_ref::<crate::module::Namespace>() {
                    if modules.insert(Rc::as_ptr(&m.module.globals) as usize) {
                        left.extend(m.module.globals.all());
                    }
                }
            }
            _ => {}
        }
    }
    seen
}
