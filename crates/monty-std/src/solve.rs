//! The native half of `solve`.

pub mod find;
pub mod lu;
pub mod ode;
pub mod spline;
pub mod wave;

use crate::kernel::{record_block, slopes_of, Dual, Fault, Function, Layout, Paths, Real, Room};
use crate::stats::{fail, nums, record};
use find::{Goal, Least};
use lu::{Complex, Lu};
use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::trace::{Block, Miss};
use monty_vm::value::{Key, Map, Object};
use monty_vm::{Error, Result, Value};
use ode::{Method, Options, Piece, Run, Slope};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

pub static PACKAGE: Package = Package {
    name: "solve",
    source: include_str!("../packages/solve.mt"),
    through: &[],
    natives: &[
        ("ode", ode_ as NativeFn),
        ("state_at", state_at),
        ("root", root),
        ("roots", roots),
        ("minimise", minimise),
        ("lowest", lowest),
        ("gradient", gradient),
        ("_integral", integral),
        ("curve", |_, a| {
            let c = spline::through(&nums(&a[0])?, &nums(&a[1])?, a[2].as_str()?)?;
            let (x, y) = (Value::nums(c.x.clone()), Value::nums(c.y.clone()));
            Ok(record(&["x", "y", "_cubics"], vec![x, y, Value::object(Cubics(Arc::new(c)))]))
        }),
        ("at", |h, a| along(h, a, false)),
        ("slope", |h, a| along(h, a, true)),
        ("area", |_, a| cubics(&a[0])?.area(a[1].as_num()?, a[2].as_num()?).map(Value::Num)),
        ("fft", |_, a| {
            let mut z: Vec<Complex> = nums(&a[0])?.into_iter().map(|x| Complex(x, 0.0)).collect();
            wave::fft(&mut z, false);
            Ok(waves(&z, 1.0))
        }),
        ("ifft", |_, a| {
            let (re, im) = (nums(&field(&a[0], "re")?)?, nums(&field(&a[0], "im")?)?);
            if re.len() != im.len() {
                return fail(format!("there are {} real parts and {} imaginary ones", re.len(), im.len()));
            }
            let mut z: Vec<Complex> = re.into_iter().zip(im).map(|(a, b)| Complex(a, b)).collect();
            wave::fft(&mut z, true);
            let n = z.len() as f64;
            Ok(waves(&z, 1.0 / n))
        }),
        ("_power", |_, a| {
            let (x, rate, window) = (nums(&a[0])?, a[1].as_num()?, a[2].as_count("the window")?);
            if x.len() < 2 || window < 2 {
                return fail("a power spectrum needs at least 2 numbers and a window of at least 2");
            }
            if !(rate > 0.0) {
                return fail(format!("the sampling rate has to be above 0, not {rate}"));
            }
            let (at, power) = wave::power(&x, rate, window);
            Ok(record(&["at", "power"], vec![Value::nums(at), Value::nums(power)]))
        }),
        ("_filter", |_, a| {
            let (x, cut, rate, order) = (nums(&a[0])?, a[1].as_num()?, a[2].as_num()?, a[3].as_count("the order")?);
            if x.len() < 2 {
                return fail("a filter needs at least 2 numbers");
            }
            if !(cut > 0.0 && cut < rate / 2.0) {
                let half = rate / 2.0;
                return fail(format!("a filter cuts between 0 and half the sampling rate, which is {half}, not at {cut}"));
            }
            if !(1..=20).contains(&order) {
                return fail(format!("a filter's order goes from 1 to 20, not {order}"));
            }
            Ok(Value::nums(wave::filter(&x, order, 2.0 * cut / rate, a[4].as_bool()?)))
        }),
    ],
};

fn waves(z: &[Complex], by: f64) -> Value {
    let part = |f: fn(&Complex) -> f64| Value::nums(z.iter().map(|z| f(z) * by).collect());
    record(&["re", "im"], vec![part(|z| z.0), part(|z| z.1)])
}

fn field(v: &Value, name: &str) -> Result<Value> {
    match v {
        Value::Record(r) => crate::kernel::field(r, name, "the record"),
        _ => fail("expected a record"),
    }
}

fn single() -> Box<dyn Fn(&Value) -> Result<Vec<Value>>> {
    Box::new(|v| Ok(vec![v.clone()]))
}

/// An error of the work itself while a function is being recorded means that
/// this way through the function has no tape. The call that follows reports it.
fn stopped<T>(host: &mut dyn Host, fault: Fault) -> Result<T> {
    if host.tracing() {
        host.random();
    }
    Err(fault.error())
}

// ── differential equations ─────────────────────────────────────────────

/// The rates on the machine that is running.
struct Live<'a> {
    host: &'a mut dyn Host,
    f: Function,
    layout: Layout,
    until: Option<Value>,
    ended: Option<f64>,
    x: Vec<f64>,
}

impl Slope<f64> for Live<'_> {
    fn at(&mut self, t: f64, y: &[f64], out: &mut [f64]) -> std::result::Result<(), Fault> {
        self.x.clear();
        self.x.push(t);
        self.x.extend_from_slice(y);
        self.f.value(self.host, &self.x, out)
    }

    fn jacobian(&mut self, t: f64, y: &[f64], out: &mut [f64]) -> std::result::Result<(), Fault> {
        let n = y.len();
        let x: Vec<f64> = std::iter::once(t).chain(y.iter().copied()).collect();
        let (mut value, mut all) = (vec![0.0; n], vec![0.0; n * (n + 1)]);
        self.f.slopes(self.host, &x, &mut value, &mut all)?;
        (0..n).for_each(|i| out[i * n..(i + 1) * n].copy_from_slice(&all[i * (n + 1) + 1..(i + 1) * (n + 1)]));
        Ok(())
    }

    fn seen(&mut self, step: &Piece<f64>) -> std::result::Result<bool, Fault> {
        let Some(until) = self.until.clone() else { return Ok(true) };
        let mut met = |t: f64| -> Result<bool> {
            self.host.call(&until, &[Value::Num(t), self.layout.build_nums(&step.at(t))])?.as_bool()
        };
        let mut before = step.from;
        // A condition that comes and goes inside one long step would be
        // missed by looking at its end alone.
        for part in 1..=8 {
            let after = step.from + step.width * f64::from(part) / 8.0;
            if !met(after)? {
                before = after;
                continue;
            }
            let mut after = after;
            for _ in 0..60 {
                let mid = 0.5 * (before + after);
                if mid == before || mid == after {
                    break;
                }
                if met(mid)? { after = mid } else { before = mid }
            }
            self.ended = Some(after);
            return Ok(false);
        }
        Ok(true)
    }
}

/// The rates from their tapes alone.
struct Taped<'a, T> {
    paths: &'a Paths,
    around: &'a [T],
    x: Vec<T>,
    room: Room<T>,
    wide: Room<Dual>,
}

impl<T: Real> Slope<T> for Taped<'_, T> {
    fn at(&mut self, t: f64, y: &[T], out: &mut [T]) -> std::result::Result<(), Fault> {
        self.x.clear();
        self.x.push(T::of(t));
        self.x.extend_from_slice(y);
        Ok(self.paths.eval(&self.x, self.around, out, &mut self.room)?)
    }

    fn jacobian(&mut self, t: f64, y: &[f64], out: &mut [f64]) -> std::result::Result<(), Fault> {
        let around: Vec<Dual> = self.around.iter().map(|a| Dual::of(a.get())).collect();
        let mut value = vec![0.0; y.len()];
        let mut at = Vec::with_capacity(y.len() + 1);
        Ok(slopes_of(y, &mut value, out, |y, out| {
            at.clear();
            at.push(Dual::of(t));
            at.extend_from_slice(y);
            self.paths.eval(&at, &around, out, &mut self.wide)
        })?)
    }
}

fn answers<T: Real>(run: &Run<T>, start: &[T], times: &[f64]) -> Vec<T> {
    let mut out = Vec::with_capacity(times.len() * start.len());
    let mut k = 0;
    for t in times {
        while k + 1 < run.pieces.len() && (t - run.pieces[k + 1].from) * run.pieces[k].width >= 0.0 {
            k += 1;
        }
        match run.pieces.get(k) {
            Some(p) if *t != times[0] => out.extend(p.at(*t)),
            _ => out.extend_from_slice(start),
        }
    }
    out
}

/// A solution as one step of a larger tape. It is given the starting state
/// and then what the rates found around them.
struct Solution {
    paths: Paths,
    options: Options,
    times: Vec<f64>,
}

impl Solution {
    fn run<T: Real>(&self, x: &[T]) -> std::result::Result<Vec<T>, Miss> {
        let (y, around) = x.split_at(self.paths.given - 1);
        let mut f = Taped { paths: &self.paths, around, x: vec![], room: Room::default(), wide: Room::default() };
        let span = (self.times[0], self.times[self.times.len() - 1]);
        let run = ode::integrate(&mut f, span, y, self.options).map_err(|_| Miss)?;
        Ok(answers(&run, y, &self.times))
    }
}

impl Block for Solution {
    fn value(&self, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Miss> {
        out.copy_from_slice(&self.run(x)?);
        Ok(())
    }

    fn slopes(&self, x: &[f64], out: &mut [f64], slopes: &mut [f64]) -> std::result::Result<(), Miss> {
        slopes_of(x, out, slopes, |x, out| {
            out.copy_from_slice(&self.run(x)?);
            Ok(())
        })
    }
}

/// The steps of a solution, for asking about a moment nobody listed.
struct Dense {
    run: Run<f64>,
    layout: Layout,
    start: Vec<f64>,
    ends: (f64, f64),
}

impl Object for Dense {
    fn type_name(&self) -> &str {
        "Steps"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn missing(v: &Value) -> bool {
    matches!(v, Value::Missing)
}

fn method(v: &Value) -> Result<Method> {
    Ok(match v.as_str()? {
        "explicit" => Method::Explicit,
        "stiff" => Method::Stiff,
        _ => Method::Auto,
    })
}

fn known(host: &mut dyn Host, xs: &[Value]) -> Result<Vec<f64>> {
    xs.iter().map(|x| host.known(x)).collect()
}

fn ode_(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let [slope, from, times, until, how, rtol, atol, most] = a else { return fail("ode wants 8 arguments") };
    let times = nums(times)?;
    if times.is_empty() {
        return fail("ode needs the times to answer for, the first being when the state is `from`");
    }
    let way = times[times.len() - 1] - times[0];
    if times.windows(2).any(|w| (w[1] - w[0]) * way < 0.0) {
        return fail("the times have to run one way, and these turn back");
    }
    let options = Options {
        method: method(how)?,
        rtol: rtol.as_num()?,
        atol: atol.as_num()?,
        most: most.as_count("the most steps")?,
    };
    if !(options.rtol >= 1e-13 && options.atol >= 0.0) {
        return fail("rtol has to be at least 1e-13, and atol at least 0");
    }
    let layout = Layout::of(from);
    let start = layout.read(from, "the state")?;
    if start.is_empty() {
        return fail("the state has no number in it to follow");
    }
    let start_at = known(host, &start)?;
    if let Some(i) = start_at.iter().position(|x| !x.is_finite()) {
        return fail(format!("the state starts with a number that is not finite, {}", layout.names()[i]));
    }
    if !missing(until) && host.tracing() {
        // When it stops depends on the numbers in a way no step of a tape can say.
        host.random();
    }
    let (into, out) = (layout.clone(), layout.clone());
    let f = Function::new(
        slope,
        start.len() + 1,
        Box::new(move |x| vec![x[0].clone(), into.build(&x[1..])]),
        Box::new(move |v| out.read(v, "the slope")),
    );
    let tracing = host.tracing();
    let mut live = Live {
        host,
        f,
        layout: layout.clone(),
        until: (!missing(until)).then(|| until.clone()),
        ended: None,
        x: vec![],
    };
    let ends = (times[0], times[times.len() - 1]);
    let run = match ode::integrate(&mut live, ends, &start_at, options) {
        Ok(run) => run,
        Err(e) => return stopped(live.host, e),
    };
    let Live { host, f, ended, .. } = live;
    let n = start.len();
    let names = ["at", "states", "end", "last", "stopped", "stiff", "steps", "_run"];
    if tracing {
        let args: Vec<Value> = start.iter().chain(&f.around).cloned().collect();
        let block = Solution { paths: f.paths, options, times: times.clone() };
        let out = record_block(host, block, &args, times.len() * n)?;
        let states: Vec<Value> = out.chunks(n).map(|y| layout.build(y)).collect();
        let last = states[states.len() - 1].clone();
        let dense = Dense { run: Run { pieces: vec![], ..run }, layout, start: start_at, ends };
        let (stiff, steps) = (dense.run.method == Method::Stiff, dense.run.steps as f64);
        return Ok(record(
            &names,
            vec![
                Value::nums(times),
                Value::list(states),
                Value::Num(ends.1),
                last,
                Value::Bool(false),
                Value::Bool(stiff),
                Value::Num(steps),
                Value::object(dense),
            ],
        ));
    }
    let end = ended.unwrap_or(ends.1);
    let times: Vec<f64> = times.into_iter().filter(|t| (end - t) * way >= 0.0).collect();
    let all = answers(&run, &start_at, &times);
    let states = all.chunks(n).map(|y| layout.build_nums(y)).collect();
    let last = run.pieces.last().map_or_else(|| start_at.clone(), |p| p.at(end));
    let (stiff, steps) = (run.method == Method::Stiff, run.steps as f64);
    let last = layout.build_nums(&last);
    let dense = Dense { run, layout, start: start_at, ends: (ends.0, end) };
    Ok(record(
        &names,
        vec![
            Value::nums(times),
            Value::list(states),
            Value::Num(end),
            last,
            Value::Bool(ended.is_some()),
            Value::Bool(stiff),
            Value::Num(steps),
            Value::object(dense),
        ],
    ))
}

fn state_at(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    if host.tracing() {
        host.random();
    }
    let held = field(&a[0], "_run")?;
    let dense = held.downcast::<Dense>()?;
    let t = a[1].as_num()?;
    let (low, high) = (dense.ends.0.min(dense.ends.1), dense.ends.0.max(dense.ends.1));
    if !(low <= t && t <= high) {
        return fail(format!("the solution runs from {low} to {high}, and {t} is outside it"));
    }
    let y = answers(&dense.run, &dense.start, &[dense.ends.0, t]);
    Ok(dense.layout.build_nums(&y[dense.start.len()..]))
}

// ── roots ──────────────────────────────────────────────────────────────

fn scalar(f: &Value) -> Function {
    Function::new(f, 1, Box::new(|x| x.to_vec()), single())
}

fn one(f: &mut Function, host: &mut dyn Host, x: f64) -> std::result::Result<f64, Fault> {
    let mut out = [0.0];
    f.value(host, &[x], &mut out)?;
    Ok(out[0])
}

/// A root as one step of a tape. It is given the two ends and then what the
/// function found around it. Its slope comes from the implicit function
/// theorem, so how the root was found does not matter.
struct RootStep(Paths);

impl Block for RootStep {
    fn value(&self, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Miss> {
        let mut room = Room::default();
        out[0] = find::root(
            &mut |at| {
                let mut y = [0.0];
                self.0.eval(&[at], &x[2..], &mut y, &mut room)?;
                Ok(y[0])
            },
            x[0],
            x[1],
        )
        .map_err(|_| Miss)?;
        Ok(())
    }

    fn slopes(&self, x: &[f64], out: &mut [f64], slopes: &mut [f64]) -> std::result::Result<(), Miss> {
        self.value(x, out)?;
        let mut all = x[1..].to_vec();
        all[0] = out[0];
        let mut room = Room::default();
        let mut row = vec![0.0; all.len()];
        slopes_of(&all, &mut [0.0], &mut row, |z, y| self.0.eval(&z[..1], &z[1..], y, &mut room))?;
        if row[0] == 0.0 {
            return Err(Miss);
        }
        (slopes[0], slopes[1]) = (0.0, 0.0);
        (2..x.len()).for_each(|j| slopes[j] = -row[j - 1] / row[0]);
        Ok(())
    }
}

fn root(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let ends = known(host, &a[1..3])?;
    let mut f = scalar(&a[0]);
    let found = match find::root(&mut |x| one(&mut f, host, x), ends[0], ends[1]) {
        Ok(x) => x,
        Err(e) => return stopped(host, e),
    };
    if !host.tracing() {
        return Ok(Value::Num(found));
    }
    let args: Vec<Value> = a[1..3].iter().chain(&f.around).cloned().collect();
    Ok(record_block(host, RootStep(f.paths), &args, 1)?.swap_remove(0))
}

/// The root of many equations, given what they found around them.
struct RootsStep {
    paths: Paths,
    start: Vec<f64>,
}

impl RootsStep {
    fn find(&self, around: &[f64]) -> std::result::Result<Vec<f64>, Miss> {
        let mut room = Room::default();
        find::roots(&mut |x, y, jac| Ok(self.paths.jacobian(x, around, y, jac, &mut room)?), &self.start)
            .map_err(|_| Miss)
    }
}

impl Block for RootsStep {
    fn value(&self, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Miss> {
        out.copy_from_slice(&self.find(x)?);
        Ok(())
    }

    fn slopes(&self, x: &[f64], out: &mut [f64], slopes: &mut [f64]) -> std::result::Result<(), Miss> {
        self.value(x, out)?;
        let (n, m) = (out.len(), x.len());
        let all: Vec<f64> = out.iter().chain(x).copied().collect();
        let mut jac = vec![0.0; n * (n + m)];
        let mut room = Room::default();
        slopes_of(&all, &mut vec![0.0; n], &mut jac, |z, y| self.paths.eval(&z[..n], &z[n..], y, &mut room))?;
        let lu = Lu::new(n, |i, j| jac[i * (n + m) + j]).ok_or(Miss)?;
        for j in 0..m {
            let mut b: Vec<f64> = (0..n).map(|i| -jac[i * (n + m) + n + j]).collect();
            lu.solve(&mut b);
            (0..n).for_each(|i| slopes[i * m + j] = b[i]);
        }
        Ok(())
    }
}

/// A function from a record of numbers, whose answer holds as many.
fn equations(f: &Value, layout: &Layout) -> Function {
    let (into, n) = (layout.clone(), layout.size());
    let read = move |v: &Value| {
        let out = Layout::of(v);
        if out.size() != n {
            return fail(format!("{n} unknowns need {n} equations, and the function gives {}", out.size()));
        }
        out.read(v, "the answer")
    };
    Function::new(f, n, Box::new(move |x| vec![into.build(x)]), Box::new(read))
}

fn roots(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let layout = Layout::of(&a[1]);
    let start = known(host, &layout.read(&a[1], "the start")?)?;
    if start.is_empty() {
        return fail("the start has no number in it to solve for");
    }
    let mut f = equations(&a[0], &layout);
    let found = match find::roots(&mut |x, y, jac| f.slopes(host, x, y, jac), &start) {
        Ok(x) => x,
        Err(e) => return stopped(host, e),
    };
    if !host.tracing() {
        return Ok(layout.build_nums(&found));
    }
    let around = std::mem::take(&mut f.around);
    Ok(layout.build(&record_block(host, RootsStep { paths: f.paths, start }, &around, found.len())?))
}

// ── least values ───────────────────────────────────────────────────────

struct Search<'a> {
    host: &'a mut dyn Host,
    f: Function,
    /// The first error, for a function that never has an answer.
    error: Option<Error>,
}

impl Search<'_> {
    fn sort(&mut self, got: std::result::Result<f64, Fault>) -> Result<Option<f64>> {
        match got {
            Ok(v) if v.is_finite() => Ok(Some(v)),
            Ok(_) => Ok(None),
            Err(e) => {
                self.error.get_or_insert(e.error());
                Ok(None)
            }
        }
    }
}

impl Goal for Search<'_> {
    fn cost(&mut self, x: &[f64]) -> Result<Option<f64>> {
        let mut out = [0.0];
        let got = self.f.value(self.host, x, &mut out).map(|()| out[0]);
        self.sort(got)
    }

    fn slopes(&mut self, x: &[f64], grad: &mut [f64]) -> Result<Option<f64>> {
        let mut out = [0.0];
        let got = self.f.slopes(self.host, x, &mut out, grad).map(|()| out[0]);
        if grad.iter().any(|g| !g.is_finite()) {
            return Ok(None);
        }
        self.sort(got)
    }
}

/// The ends of each number's range. `v` is laid out as the start is, or in
/// part, or missing.
pub fn bounds(v: &Value, layout: &Layout, open: f64) -> Result<Vec<f64>> {
    fn walk(v: Option<&Value>, layout: &Layout, open: f64, out: &mut Vec<f64>) -> Result<()> {
        match (layout, v) {
            (_, None | Some(Value::Missing)) => out.extend(std::iter::repeat_n(open, layout.size())),
            (Layout::Fixed(_), _) => {}
            // One number bounds every number below it.
            (l, Some(Value::Num(x))) => out.extend(std::iter::repeat_n(*x, l.size())),
            (Layout::List(parts), Some(Value::List(l))) => {
                let l = l.borrow().to_values();
                if l.len() != parts.len() {
                    return fail(format!("there are {} bounds for a list of {}", l.len(), parts.len()));
                }
                for (p, v) in parts.iter().zip(&l) {
                    walk(Some(v), p, open, out)?;
                }
            }
            (Layout::Record(shape, parts), Some(Value::Record(r))) => {
                if let Some(n) = r.shape.names.iter().find(|n| shape.index(n).is_none()) {
                    return fail(format!("there is a bound for '{n}', which is not a parameter"));
                }
                for (name, p) in shape.names.iter().zip(parts) {
                    walk(r.get(name).as_ref(), p, open, out)?;
                }
            }
            _ => return fail("the bounds are not laid out as the start is"),
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(Some(v), layout, open, &mut out)?;
    Ok(out)
}

pub fn within(x: &[f64], low: &[f64], high: &[f64], names: &[String]) -> Result<()> {
    for i in 0..x.len() {
        if !(low[i] < high[i]) {
            return fail(format!("the bounds of {} leave no room, from {} to {}", names[i], low[i], high[i]));
        }
        if !(low[i] <= x[i] && x[i] <= high[i]) {
            return fail(format!("{} starts at {}, outside its bounds of {} to {}", names[i], x[i], low[i], high[i]));
        }
    }
    Ok(())
}

fn minimise(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    if host.tracing() {
        host.random();
    }
    let layout = Layout::of(&a[1]);
    let into = layout.clone();
    let start: Vec<f64> = known(host, &layout.read(&a[1], "the start")?)?;
    if start.is_empty() {
        return fail("the start has no number in it to change");
    }
    let (low, high) = (bounds(&a[2], &layout, f64::NEG_INFINITY)?, bounds(&a[3], &layout, f64::INFINITY)?);
    within(&start, &low, &high, &layout.names())?;
    let f = Function::new(&a[0], start.len(), Box::new(move |x| vec![into.build(x)]), single());
    let most = a[5].as_count("the most rounds")?;
    let how = a[4].as_str()?;
    let mut goal = Search { host, f, error: None };
    let found = match how {
        "simplex" => find::simplex(&mut goal, &start, &low, &high, most),
        _ => find::descend(&mut goal, &start, &low, &high, most),
    };
    let Least { at, value, converged, rounds, trouble } = match (found, goal.error) {
        (Err(_), Some(e)) => return Err(e),
        (found, _) => found?,
    };
    Ok(record(
        &["at", "value", "converged", "rounds", "trouble"],
        vec![
            layout.build_nums(&at),
            Value::Num(value),
            Value::Bool(converged),
            Value::Num(rounds as f64),
            Value::str(trouble),
        ],
    ))
}

fn gradient(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    if host.tracing() {
        host.random();
    }
    let layout = Layout::of(&a[1]);
    let at = known(host, &layout.read(&a[1], "the point")?)?;
    let into = layout.clone();
    let mut f = Function::new(&a[0], at.len(), Box::new(move |x| vec![into.build(x)]), single());
    let (mut out, mut grad) = ([0.0], vec![0.0; at.len()]);
    f.slopes(host, &at, &mut out, &mut grad).map_err(Fault::error)?;
    let pairs = layout.names().into_iter().zip(grad).map(|(k, v)| (Key::new(Value::str(k)), v));
    let map = pairs.map(|(k, v)| Ok((k?, Value::Num(v)))).collect::<Result<Map>>()?;
    Ok(Value::Map(Rc::new(RefCell::new(map))))
}

fn lowest(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let (low, high) = (a[1].as_num()?, a[2].as_num()?);
    if !(low < high) {
        return fail(format!("there is nothing between {low} and {high}"));
    }
    if host.tracing() {
        host.random();
    }
    let mut f = scalar(&a[0]);
    let (x, _) = find::lowest(&mut |x| one(&mut f, host, x), low, high).map_err(Fault::error)?;
    Ok(Value::Num(x))
}

// ── areas and curves ───────────────────────────────────────────────────

/// An area as one step of a tape, given the two ends and then what the
/// function found around it.
struct AreaStep {
    paths: Paths,
    rtol: f64,
    atol: f64,
}

impl AreaStep {
    fn run<T: Real>(&self, x: &[T]) -> std::result::Result<T, Miss> {
        let mut room = Room::default();
        let mut f = |at: T| {
            let mut y = [T::of(0.0)];
            self.paths.eval(&[at], &x[2..], &mut y, &mut room)?;
            Ok(y[0])
        };
        find::area(&mut f, x[0], x[1], self.rtol, self.atol).map(|a| a.0).map_err(|_| Miss)
    }
}

impl Block for AreaStep {
    fn value(&self, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Miss> {
        out[0] = self.run(x)?;
        Ok(())
    }

    fn slopes(&self, x: &[f64], out: &mut [f64], slopes: &mut [f64]) -> std::result::Result<(), Miss> {
        slopes_of(x, out, slopes, |x, out| {
            out[0] = self.run(x)?;
            Ok(())
        })
    }
}

fn integral(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let ends = known(host, &a[1..3])?;
    let (rtol, atol) = (a[3].as_num()?, a[4].as_num()?);
    let mut f = scalar(&a[0]);
    let (value, error) = match find::area(&mut |x| one(&mut f, host, x), ends[0], ends[1], rtol, atol) {
        Ok(x) => x,
        Err(e) => return stopped(host, e),
    };
    let value = if host.tracing() {
        let args: Vec<Value> = a[1..3].iter().chain(&f.around).cloned().collect();
        record_block(host, AreaStep { paths: f.paths, rtol, atol }, &args, 1)?.swap_remove(0)
    } else {
        Value::Num(value)
    };
    Ok(Value::Tuple(Rc::new(vec![value, Value::Num(error)])))
}

struct Cubics(Arc<spline::Spline>);

fn cubics(curve: &Value) -> Result<Arc<spline::Spline>> {
    Ok(field(curve, "_cubics")?.downcast::<Cubics>()?.0.clone())
}

impl Object for Cubics {
    fn type_name(&self) -> &str {
        "Cubics"
    }

    fn present(&self) -> String {
        let s = &self.0;
        format!("cubics through {} points, from {} to {}", s.x.len(), s.x[0], s.x[s.x.len() - 1])
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A height of a curve at a number on the tape, so that a measured input can
/// drive a model.
struct Height(Arc<spline::Spline>);

impl Block for Height {
    fn value(&self, x: &[f64], out: &mut [f64]) -> std::result::Result<(), Miss> {
        out[0] = self.0.at(x[0]).map_err(|_| Miss)?;
        Ok(())
    }

    fn slopes(&self, x: &[f64], out: &mut [f64], slopes: &mut [f64]) -> std::result::Result<(), Miss> {
        self.value(x, out)?;
        slopes[0] = self.0.slope(x[0]).map_err(|_| Miss)?;
        Ok(())
    }
}

fn along(host: &mut dyn Host, a: &[Value], slope: bool) -> Result<Value> {
    let c = cubics(&a[0])?;
    if matches!(a[1], Value::Sym(_)) && !slope {
        return Ok(record_block(host, Height(c), &a[1..2], 1)?.swap_remove(0));
    }
    let x = a[1].as_num()?;
    if slope { c.slope(x) } else { c.at(x) }.map(Value::Num)
}
