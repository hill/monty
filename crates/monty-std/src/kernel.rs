//! Running a Monty function many times over: as a tape while it has one, and
//! by calling it when it does not.

use monty_vm::native::Host;
pub use monty_vm::trace::Miss;
use monty_vm::trace::{holds, Block, Step, Tape};
use monty_vm::value::{Record, Shape};
use monty_vm::{Error, Result, Value};
use std::ops::{Add, Div, Mul, Neg, Sub};
use std::rc::Rc;

// ── numbers that carry slopes ──────────────────────────────────────────

pub trait Real:
    Copy
    + Send
    + Sync
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Mul<f64, Output = Self>
    + Neg<Output = Self>
{
    /// How many slopes travel with the number.
    const SLOPES: usize;
    fn of(x: f64) -> Self;
    fn get(self) -> f64;
    fn slope(&self, i: usize) -> f64;
    fn with_slope(x: f64, i: usize) -> Self;
    /// A value whose slope is `a` times that of x plus `b` times that of y.
    fn chain(value: f64, a: f64, x: Self, b: f64, y: Self) -> Self;
    /// Room for a number to be put together slope by slope.
    fn set_slope(&mut self, i: usize, to: f64);
}

impl Real for f64 {
    const SLOPES: usize = 0;
    fn of(x: f64) -> f64 {
        x
    }
    fn get(self) -> f64 {
        self
    }
    fn slope(&self, _: usize) -> f64 {
        0.0
    }
    fn with_slope(x: f64, _: usize) -> f64 {
        x
    }
    fn chain(value: f64, _: f64, _: f64, _: f64, _: f64) -> f64 {
        value
    }
    fn set_slope(&mut self, _: usize, _: f64) {}
}

/// Slopes are worked out eight at a time, which fits the vector units.
pub const WIDE: usize = 8;

#[derive(Clone, Copy)]
pub struct Dual {
    v: f64,
    d: [f64; WIDE],
}

impl Real for Dual {
    const SLOPES: usize = WIDE;
    fn of(v: f64) -> Dual {
        Dual { v, d: [0.0; WIDE] }
    }
    fn get(self) -> f64 {
        self.v
    }
    fn slope(&self, i: usize) -> f64 {
        self.d[i]
    }
    fn with_slope(v: f64, i: usize) -> Dual {
        let mut d = [0.0; WIDE];
        d[i] = 1.0;
        Dual { v, d }
    }
    #[inline]
    fn chain(v: f64, a: f64, x: Dual, b: f64, y: Dual) -> Dual {
        Dual { v, d: std::array::from_fn(|i| a * x.d[i] + b * y.d[i]) }
    }
    fn set_slope(&mut self, i: usize, to: f64) {
        self.d[i] = to;
    }
}

impl Add for Dual {
    type Output = Dual;
    #[inline]
    fn add(self, o: Dual) -> Dual {
        Dual { v: self.v + o.v, d: std::array::from_fn(|i| self.d[i] + o.d[i]) }
    }
}
impl Sub for Dual {
    type Output = Dual;
    #[inline]
    fn sub(self, o: Dual) -> Dual {
        Dual { v: self.v - o.v, d: std::array::from_fn(|i| self.d[i] - o.d[i]) }
    }
}
impl Mul for Dual {
    type Output = Dual;
    #[inline]
    fn mul(self, o: Dual) -> Dual {
        Dual::chain(self.v * o.v, o.v, self, self.v, o)
    }
}
impl Div for Dual {
    type Output = Dual;
    #[inline]
    fn div(self, o: Dual) -> Dual {
        let v = self.v / o.v;
        Dual::chain(v, 1.0 / o.v, self, -v / o.v, o)
    }
}
impl Mul<f64> for Dual {
    type Output = Dual;
    #[inline]
    fn mul(self, k: f64) -> Dual {
        Dual { v: self.v * k, d: self.d.map(|x| x * k) }
    }
}
impl Neg for Dual {
    type Output = Dual;
    #[inline]
    fn neg(self) -> Dual {
        Dual { v: -self.v, d: self.d.map(|x| -x) }
    }
}

// ── tapes ──────────────────────────────────────────────────────────────

type Tried = std::result::Result<(), Miss>;

/// Works out every number on the tape. `slopes` is filled with those of each
/// block on the way, for `backward` to use.
fn forward<T: Real>(tape: &Tape, x: &[T], vals: &mut Vec<T>, mut slopes: Option<&mut Vec<Vec<f64>>>) -> Tried {
    vals.clear();
    // What was found around the function has a step of its own.
    vals.extend_from_slice(&x[..tape.given]);
    for step in &tape.steps {
        let v = |i: &u32| vals[*i as usize];
        let next = match step {
            Step::Const(c) => T::of(*c),
            Step::Around(j) => x[tape.given + *j as usize],
            Step::Add(a, b) => v(a) + v(b),
            Step::Sub(a, b) => v(a) - v(b),
            Step::Mul(a, b) => v(a) * v(b),
            Step::Div(a, b) => {
                if v(b).get() == 0.0 {
                    return Err(Miss);
                }
                v(a) / v(b)
            }
            Step::Neg(a) => -v(a),
            Step::One(f, a) => {
                let a = v(a);
                let got = (f.value)(a.get());
                if !got.is_finite() {
                    return Err(Miss);
                }
                let slope = if T::SLOPES > 0 { (f.slope)(a.get(), got) } else { 0.0 };
                T::chain(got, slope, a, 0.0, a)
            }
            Step::Two(f, a, b) => {
                let (a, b) = (v(a), v(b));
                let got = (f.value)(a.get(), b.get());
                if !got.is_finite() {
                    return Err(Miss);
                }
                let (p, q) = if T::SLOPES > 0 { (f.slopes)(a.get(), b.get(), got) } else { (0.0, 0.0) };
                T::chain(got, p, a, q, b)
            }
            Step::Sum(args) => args.iter().fold(T::of(0.0), |acc, a| acc + v(a)),
            Step::Check { op, a, b, held } => {
                if holds(*op, v(a).get(), v(b).get()) != *held {
                    return Err(Miss);
                }
                continue;
            }
            Step::Block { f, args, outs } => {
                let at: Vec<T> = args.iter().map(v).collect();
                let x: Vec<f64> = at.iter().map(|a| a.get()).collect();
                let mut out = vec![0.0; *outs as usize];
                if T::SLOPES == 0 && slopes.is_none() {
                    f.value(&x, &mut out)?;
                    vals.extend(out.into_iter().map(T::of));
                    continue;
                }
                let mut jac = vec![0.0; out.len() * x.len()];
                f.slopes(&x, &mut out, &mut jac)?;
                for (i, value) in out.into_iter().enumerate() {
                    let row = &jac[i * x.len()..(i + 1) * x.len()];
                    vals.push(row.iter().zip(&at).fold(T::of(value), |acc, (k, a)| {
                        T::chain(value, 1.0, acc, *k, *a)
                    }));
                }
                if let Some(s) = slopes.as_mut() {
                    s.push(jac);
                }
                continue;
            }
        };
        vals.push(next);
    }
    Ok(())
}

/// Carries what the answers are worth back to the inputs. `worth` starts with
/// that of each number on the tape taken alone. Only a function with nothing
/// around it is asked this.
fn backward(tape: &Tape, vals: &[f64], worth: &mut [f64], slopes: &[Vec<f64>]) {
    let mut end = tape.size;
    let mut block = slopes.len();
    for step in tape.steps.iter().rev() {
        let v = |i: &u32| vals[*i as usize];
        match step {
            Step::Check { .. } => continue,
            Step::Block { args, outs, .. } => {
                end -= *outs as usize;
                block -= 1;
                for i in 0..*outs as usize {
                    let w = worth[end + i];
                    if w != 0.0 {
                        for (j, a) in args.iter().enumerate() {
                            worth[*a as usize] += w * slopes[block][i * args.len() + j];
                        }
                    }
                }
                continue;
            }
            _ => end -= 1,
        }
        let w = worth[end];
        if w == 0.0 {
            continue;
        }
        let mut give = |i: &u32, w: f64| worth[*i as usize] += w;
        match step {
            Step::Add(a, b) => {
                give(a, w);
                give(b, w);
            }
            Step::Sub(a, b) => {
                give(a, w);
                give(b, -w);
            }
            Step::Mul(a, b) => {
                give(a, w * v(b));
                give(b, w * v(a));
            }
            Step::Div(a, b) => {
                give(a, w / v(b));
                give(b, -w * vals[end] / v(b));
            }
            Step::Neg(a) => give(a, -w),
            Step::One(f, a) => give(a, w * (f.slope)(v(a), vals[end])),
            Step::Two(f, a, b) => {
                let (p, q) = (f.slopes)(v(a), v(b), vals[end]);
                give(a, w * p);
                give(b, w * q);
            }
            Step::Sum(args) => args.iter().for_each(|a| give(a, w)),
            Step::Const(_) | Step::Around(_) | Step::Check { .. } | Step::Block { .. } => {}
        }
    }
}

/// Every way through a function that has been written down so far. This much
/// of it can cross to another thread.
pub struct Paths {
    pub given: usize,
    /// Each tape, with the place among `around` of what it found around it.
    tapes: Vec<(Tape, Vec<usize>)>,
}

/// Room to work in, kept between calls.
pub struct Room<T> {
    x: Vec<T>,
    vals: Vec<T>,
    /// The tape that answered last, which will most likely answer next.
    last: usize,
}

impl<T> Default for Room<T> {
    fn default() -> Self {
        Room { x: Vec::new(), vals: Vec::new(), last: 0 }
    }
}

/// Which path it was, its answers, and room for what one more of each adds.
pub type Worth<'a> = dyn FnMut(usize, &[f64], &mut [f64]) -> f64 + 'a;

impl Paths {
    pub fn empty(given: usize) -> Paths {
        Paths { given, tapes: Vec::new() }
    }

    /// Finds the tape that these numbers follow. `room.vals` then holds
    /// every number on it.
    fn follow<T: Real>(
        &self,
        given: &[T],
        around: &[T],
        room: &mut Room<T>,
        mut slopes: Option<&mut Vec<Vec<f64>>>,
    ) -> std::result::Result<&Tape, Miss> {
        let n = self.tapes.len();
        for k in 0..n {
            let at = (room.last + k) % n;
            let (tape, places) = &self.tapes[at];
            room.x.clear();
            room.x.extend_from_slice(given);
            room.x.extend(places.iter().map(|p| around[*p]));
            if let Some(s) = slopes.as_mut() {
                s.clear();
            }
            if forward(tape, &room.x, &mut room.vals, slopes.as_deref_mut()).is_ok() {
                room.last = at;
                return Ok(tape);
            }
        }
        Err(Miss)
    }

    pub fn eval<T: Real>(&self, given: &[T], around: &[T], out: &mut [T], room: &mut Room<T>) -> Tried {
        let tape = self.follow(given, around, room, None)?;
        out.iter_mut().zip(&tape.outs).for_each(|(o, at)| *o = room.vals[*at as usize]);
        Ok(())
    }

    /// The answers, and the slope along each given number of the total that
    /// `worth` makes of them. `worth` is handed the index of the path, the
    /// answers, and room for what one more of each would add. It gives the
    /// total, which is passed on.
    pub fn gradient(
        &self,
        given: &[f64],
        room: &mut Room<f64>,
        grad: &mut [f64],
        worth: &mut Worth,
    ) -> std::result::Result<f64, Miss> {
        let mut slopes = Vec::new();
        let tape = self.follow(given, &[], room, Some(&mut slopes))?;
        let outs: Vec<f64> = tape.outs.iter().map(|at| room.vals[*at as usize]).collect();
        let mut each = vec![0.0; outs.len()];
        let total = worth(room.last, &outs, &mut each);
        let mut all = vec![0.0; tape.size];
        tape.outs.iter().zip(&each).for_each(|(at, w)| all[*at as usize] += w);
        backward(tape, &room.vals, &mut all, &slopes);
        grad.copy_from_slice(&all[..given.len()]);
        Ok(total)
    }

    /// The answers, and the slope of answer i along input j at
    /// `jac[i * given.len() + j]`.
    pub fn jacobian(&self, given: &[f64], around: &[f64], out: &mut [f64], jac: &mut [f64], room: &mut Room<Dual>) -> Tried {
        slopes_of(given, out, jac, |x, out| {
            let around: Vec<Dual> = around.iter().map(|x| Dual::of(*x)).collect();
            self.eval(x, &around, out, room)
        })
    }
}

/// Fills a Jacobian eight columns at a time.
pub fn slopes_of(
    x: &[f64],
    out: &mut [f64],
    jac: &mut [f64],
    mut f: impl FnMut(&[Dual], &mut [Dual]) -> Tried,
) -> Tried {
    let mut wide = vec![Dual::of(0.0); out.len()];
    let mut from = 0;
    loop {
        let at: Vec<Dual> = (0..x.len())
            .map(|j| if (from..from + WIDE).contains(&j) { Dual::with_slope(x[j], j - from) } else { Dual::of(x[j]) })
            .collect();
        f(&at, &mut wide)?;
        for (i, w) in wide.iter().enumerate() {
            out[i] = w.get();
            for j in from..(from + WIDE).min(x.len()) {
                jac[i * x.len() + j] = w.slope(j - from);
            }
        }
        from += WIDE;
        if from >= x.len() {
            return Ok(());
        }
    }
}

// ── functions ──────────────────────────────────────────────────────────

/// What stops a piece of numerical work that was calling a function.
pub enum Fault {
    /// Only another recording can say. It never reaches the program.
    Miss,
    Error(Error),
}

impl From<Error> for Fault {
    fn from(e: Error) -> Fault {
        Fault::Error(e)
    }
}

impl From<Miss> for Fault {
    fn from(_: Miss) -> Fault {
        Fault::Miss
    }
}

impl Fault {
    pub fn error(self) -> Error {
        match self {
            Fault::Error(e) => e,
            Fault::Miss => Error::new("this has no tape", 0),
        }
    }
}

type Make = Box<dyn Fn(&[Value]) -> Vec<Value>>;
/// Takes an answer apart into its numbers.
pub type Read = Box<dyn Fn(&Value) -> Result<Vec<Value>>>;

/// More ways through than this and a tape is not worth looking for.
const MOST_PATHS: usize = 200;

/// A Monty function from numbers to numbers.
pub struct Function {
    f: Value,
    make: Make,
    read: Read,
    pub paths: Paths,
    /// Numbers of an outer recording that the function uses, and their worth.
    pub around: Vec<Value>,
    pub around_at: Vec<f64>,
    /// It has no tape, so it is called each time.
    pub plain: bool,
    room: Room<f64>,
    wide: Room<Dual>,
}

impl Function {
    pub fn new(f: &Value, given: usize, make: Make, read: Read) -> Function {
        Function {
            f: f.clone(),
            make,
            read,
            paths: Paths::empty(given),
            around: Vec::new(),
            around_at: Vec::new(),
            plain: false,
            room: Room::default(),
            wide: Room::default(),
        }
    }

    /// Writes down the way the function goes for these numbers. False when it
    /// has no tape there.
    pub fn learn(&mut self, host: &mut dyn Host, at: &[f64]) -> Result<bool> {
        if self.plain || self.paths.tapes.len() >= MOST_PATHS {
            self.plain = true;
            return Ok(false);
        }
        let Some(mut traced) = host.trace(&self.f, at, &mut |x| (self.make)(x)) else { return Ok(false) };
        let answer = traced.answer.clone();
        let outs = (self.read)(&answer)?.iter().map(|v| traced.place(v)).collect::<Result<Vec<u32>>>()?;
        let mut places = Vec::new();
        for v in &traced.around {
            let same = |a: &Value| matches!((a, v), (Value::Sym(a), Value::Sym(b)) if a == b);
            let at = match self.around.iter().position(same) {
                Some(at) => at,
                None => {
                    self.around_at.push(host.known(v)?);
                    self.around.push(v.clone());
                    self.around.len() - 1
                }
            };
            places.push(at);
        }
        self.paths.tapes.push((traced.finish(&outs), places));
        self.room.last = self.paths.tapes.len() - 1;
        self.wide.last = self.room.last;
        Ok(true)
    }

    /// Calls the function in the ordinary way.
    pub fn ask(&self, host: &mut dyn Host, x: &[f64]) -> Result<Vec<Value>> {
        let args: Vec<Value> = x.iter().map(|x| Value::Num(*x)).collect();
        (self.read)(&host.call(&self.f, &(self.make)(&args))?)
    }

    fn ask_nums(&self, host: &mut dyn Host, x: &[f64], out: &mut [f64]) -> Result<()> {
        for (o, v) in out.iter_mut().zip(self.ask(host, x)?) {
            *o = v.as_num()?;
        }
        Ok(())
    }

    pub fn value(&mut self, host: &mut dyn Host, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Fault> {
        if !self.plain {
            if self.paths.eval(x, &self.around_at, out, &mut self.room).is_ok() {
                return Ok(());
            }
            if self.learn(host, x)? {
                self.paths.eval(x, &self.around_at, out, &mut self.room)?;
                return Ok(());
            }
        }
        if host.tracing() {
            return Err(Fault::Miss);
        }
        self.ask_nums(host, x, out)?;
        // The call went well and the recording did not, so none will.
        self.plain = true;
        Ok(())
    }

    /// Slopes from the tape, or from central differences without one.
    pub fn slopes(
        &mut self,
        host: &mut dyn Host,
        x: &[f64],
        out: &mut [f64],
        jac: &mut [f64],
    ) -> std::result::Result<(), Fault> {
        self.value(host, x, out)?;
        if !self.plain {
            let Function { paths, around_at, wide, .. } = self;
            return Ok(paths.jacobian(x, around_at, out, jac, wide)?);
        }
        let mut at = x.to_vec();
        let (mut up, mut down) = (out.to_vec(), out.to_vec());
        for j in 0..x.len() {
            let h = f64::EPSILON.cbrt() * x[j].abs().max(1e-3);
            at[j] = x[j] + h;
            let above = self.ask_nums(host, &at, &mut up);
            at[j] = x[j] - h;
            let below = self.ask_nums(host, &at, &mut down);
            at[j] = x[j];
            // At the edge of where the function has an answer, one side has to do.
            let width = match (above, below) {
                (Ok(()), Ok(())) => 2.0 * h,
                (Ok(()), Err(_)) => {
                    down.copy_from_slice(out);
                    h
                }
                (Err(_), Ok(())) => {
                    up.copy_from_slice(out);
                    h
                }
                (Err(e), Err(_)) => return Err(Fault::Error(e)),
            };
            for i in 0..out.len() {
                jac[i * x.len() + j] = (up[i] - down[i]) / width;
            }
        }
        Ok(())
    }
}

/// Answers a block for the machine, which puts one step on the outer tape.
pub fn record_block(host: &mut dyn Host, f: impl Block + 'static, args: &[Value], outs: usize) -> Result<Vec<Value>> {
    host.apply_block(std::sync::Arc::new(f), args, outs)
}

// ── records of numbers ─────────────────────────────────────────────────

/// Where the numbers sit in a value made of records and lists of them, so
/// that it can be taken apart and put back together.
#[derive(Clone)]
pub enum Layout {
    Num,
    /// Anything that is no number stays as it is.
    Fixed(Value),
    List(Vec<Layout>),
    Record(Rc<Shape>, Vec<Layout>),
}

impl Layout {
    pub fn of(v: &Value) -> Layout {
        match v {
            Value::Num(_) | Value::Sym(_) => Layout::Num,
            Value::List(l) => Layout::List(l.borrow().to_values().iter().map(Layout::of).collect()),
            Value::Record(r) => {
                Layout::Record(r.shape.clone(), r.values.borrow().iter().map(Layout::of).collect())
            }
            v => Layout::Fixed(v.clone()),
        }
    }

    pub fn size(&self) -> usize {
        match self {
            Layout::Num => 1,
            Layout::Fixed(_) => 0,
            Layout::List(parts) | Layout::Record(_, parts) => parts.iter().map(Layout::size).sum(),
        }
    }

    pub fn build(&self, from: &[Value]) -> Value {
        self.put(&mut from.iter())
    }

    pub fn build_nums(&self, from: &[f64]) -> Value {
        self.build(&from.iter().map(|x| Value::Num(*x)).collect::<Vec<_>>())
    }

    fn put(&self, from: &mut std::slice::Iter<Value>) -> Value {
        match self {
            Layout::Num => from.next().cloned().unwrap_or(Value::Nil),
            Layout::Fixed(v) => v.clone(),
            Layout::List(parts) => {
                let items: Vec<Value> = parts.iter().map(|p| p.put(from)).collect();
                match items.iter().map(|v| if let Value::Num(x) = v { Some(*x) } else { None }).collect() {
                    Some(nums) if !items.is_empty() => Value::nums(nums),
                    _ => Value::list(items),
                }
            }
            Layout::Record(shape, parts) => Value::record(shape, parts.iter().map(|p| p.put(from)).collect()),
        }
    }

    /// The numbers of a value of this layout. `what` names the value when it
    /// has another.
    pub fn read(&self, v: &Value, what: &str) -> Result<Vec<Value>> {
        let mut out = Vec::with_capacity(self.size());
        self.take(v, what, &mut out)?;
        Ok(out)
    }

    fn take(&self, v: &Value, what: &str, out: &mut Vec<Value>) -> Result<()> {
        match (self, v) {
            (Layout::Num, Value::Num(_) | Value::Sym(_)) => out.push(v.clone()),
            (Layout::Fixed(_), _) => {}
            (Layout::List(parts), Value::List(l)) => {
                let items = l.borrow().to_values();
                if items.len() != parts.len() {
                    let (got, want) = (items.len(), parts.len());
                    return Err(Error::new(format!("{what} has a list of {got} where it needs {want}"), 0));
                }
                for (p, item) in parts.iter().zip(&items) {
                    p.take(item, what, out)?;
                }
            }
            (Layout::Record(shape, parts), Value::Record(r)) => {
                for (name, p) in shape.names.iter().zip(parts) {
                    p.take(&field(r, name, what)?, what, out)?;
                }
            }
            _ => return Err(Error::new(format!("{what} is not laid out as it was at the start"), 0)),
        }
        Ok(())
    }

    /// What each number is called, as `km` or `z[3]`.
    pub fn names(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.name("", &mut out);
        out
    }

    fn name(&self, so_far: &str, out: &mut Vec<String>) {
        match self {
            Layout::Num => out.push(if so_far.is_empty() { "value".into() } else { so_far.into() }),
            Layout::Fixed(_) => {}
            Layout::List(parts) => {
                parts.iter().enumerate().for_each(|(i, p)| p.name(&format!("{so_far}[{i}]"), out));
            }
            Layout::Record(shape, parts) => {
                for (n, p) in shape.names.iter().zip(parts) {
                    p.name(&if so_far.is_empty() { n.to_string() } else { format!("{so_far}.{n}") }, out);
                }
            }
        }
    }
}

pub fn field(r: &Record, name: &str, what: &str) -> Result<Value> {
    match r.shape.index(name) {
        Some(i) => Ok(r.values.borrow()[i].clone()),
        None => Err(Error::new(format!("{what} has no field '{name}'"), 0)),
    }
}
