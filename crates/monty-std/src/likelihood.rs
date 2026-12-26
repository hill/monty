//! How probable a model makes what was seen. The model is a Monty function
//! that gives a distribution for each observation.

use crate::families::{given, known, no_density, seen, Kind};
use crate::kernel::{Fault, Function, Layout, Miss, Paths, Room};
use crate::stats::{elements, fail};
use monty_vm::native::Host;
use monty_vm::{Result, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// What of a likelihood can cross to another thread.
pub struct Frozen {
    paths: Paths,
    /// The families along each path, one for each observation.
    kinds: Vec<Vec<Kind>>,
    seen: Vec<f64>,
}

/// The log density of each observation, given the parameters of all of them
/// one after another.
fn each(kinds: &[Kind], seen: &[f64], params: &[f64], mut found: impl FnMut(usize, f64, usize)) {
    let mut from = 0;
    for (i, (kind, x)) in kinds.iter().zip(seen).enumerate() {
        let to = from + kind.params().len();
        found(i, kind.log_density(*x, &params[from..to]), from);
        from = to;
    }
}

impl Frozen {
    pub fn empty() -> Frozen {
        Frozen { paths: Paths::empty(0), kinds: vec![], seen: vec![] }
    }

    /// The log likelihood, and its slope along each parameter.
    pub fn gradient(&self, x: &[f64], grad: &mut [f64], room: &mut Room<f64>) -> std::result::Result<f64, Miss> {
        let mut slopes = [0.0; 8];
        self.paths.gradient(x, room, grad, &mut |path, params, worth| {
            let kinds = &self.kinds[path];
            let mut total = 0.0;
            each(kinds, &self.seen, params, |i, density, from| {
                total += density;
                if density.is_finite() {
                    let n = kinds[i].params().len();
                    kinds[i].slopes(self.seen[i], &params[from..from + n], &mut slopes[..=n]);
                    worth[from..from + n].copy_from_slice(&slopes[1..=n]);
                }
            });
            total
        })
    }

    /// The log density of each observation from the tapes alone.
    pub fn pointwise(&self, x: &[f64], room: &mut Room<f64>) -> std::result::Result<Vec<f64>, Miss> {
        let mut out = Vec::with_capacity(self.seen.len());
        self.paths.gradient(x, room, &mut vec![0.0; x.len()], &mut |path, params, _| {
            each(&self.kinds[path], &self.seen, params, |_, density, _| out.push(density));
            0.0
        })?;
        Ok(out)
    }

    pub fn learnt(&self) -> bool {
        !self.kinds.is_empty()
    }
}

pub struct Likelihood {
    f: Function,
    kinds: Rc<RefCell<Vec<Kind>>>,
    pub frozen: Frozen,
}

impl Likelihood {
    /// `f` takes a value of this layout and gives as many distributions as
    /// there are observations.
    pub fn new(f: &Value, layout: &Layout, data: &Value) -> Result<Likelihood> {
        let seen = elements(data)?.iter().map(seen).collect::<Result<Vec<f64>>>()?;
        if seen.is_empty() {
            return fail("there are no observations to learn from");
        }
        let kinds: Rc<RefCell<Vec<Kind>>> = Rc::default();
        let (into, noted, n) = (layout.clone(), kinds.clone(), seen.len());
        let read = move |v: &Value| {
            let laws = elements(v)?;
            if laws.len() != n {
                return fail(format!("the model gives {} distributions for {n} observations", laws.len()));
            }
            let mut out = Vec::new();
            let mut kinds = noted.borrow_mut();
            kinds.clear();
            for (i, law) in laws.iter().enumerate() {
                let (kind, params) =
                    known(law).ok_or_else(|| no_density(&format!("the model's distribution for observation {i}")))?;
                kinds.push(kind);
                out.extend(params);
            }
            Ok(out)
        };
        let f = Function::new(f, layout.size(), Box::new(move |x| vec![into.build(x)]), Box::new(read));
        Ok(Likelihood { f, kinds, frozen: Frozen { paths: Paths::empty(layout.size()), kinds: vec![], seen } })
    }

    /// For a function that gives the log density of each observation itself.
    pub fn itself(f: &Value, layout: &Layout, count: usize) -> Likelihood {
        let kinds: Rc<RefCell<Vec<Kind>>> = Rc::default();
        let (into, noted) = (layout.clone(), kinds.clone());
        let read = move |v: &Value| {
            let logs = elements(v)?;
            if logs.len() != count {
                return fail(format!("the model gave {count} log densities, and here it gives {}", logs.len()));
            }
            *noted.borrow_mut() = vec![given(); count];
            Ok(logs)
        };
        let f = Function::new(f, layout.size(), Box::new(move |x| vec![into.build(x)]), Box::new(read));
        let frozen = Frozen { paths: Paths::empty(layout.size()), kinds: vec![], seen: vec![0.0; count] };
        Likelihood { f, kinds, frozen }
    }

    /// Writes down the way the model goes here. False when it has no tape.
    pub fn learn(&mut self, host: &mut dyn Host, x: &[f64]) -> Result<bool> {
        // The function records into its own paths, which live in `frozen`.
        std::mem::swap(&mut self.f.paths, &mut self.frozen.paths);
        let learnt = self.f.learn(host, x);
        std::mem::swap(&mut self.f.paths, &mut self.frozen.paths);
        if let Ok(true) = learnt {
            self.frozen.kinds.push(self.kinds.borrow().clone());
        }
        learnt
    }

    pub fn count(&self) -> usize {
        self.frozen.seen.len()
    }

    pub fn plain(&self) -> bool {
        self.f.plain
    }

    /// The log density of each observation.
    pub fn pointwise(&mut self, host: &mut dyn Host, x: &[f64]) -> Result<Vec<f64>> {
        let params = self.f.ask(host, x)?.iter().map(Value::as_num).collect::<Result<Vec<f64>>>()?;
        let mut out = Vec::with_capacity(self.frozen.seen.len());
        each(&self.kinds.borrow(), &self.frozen.seen, &params, |_, density, _| out.push(density));
        Ok(out)
    }

    pub fn total(&mut self, host: &mut dyn Host, x: &[f64]) -> Result<f64> {
        Ok(self.pointwise(host, x)?.iter().sum())
    }

    /// The log likelihood and its slopes, by calling the model where it has no
    /// tape.
    pub fn gradient(
        &mut self,
        host: &mut dyn Host,
        x: &[f64],
        grad: &mut [f64],
        room: &mut Room<f64>,
    ) -> std::result::Result<f64, Fault> {
        if !self.f.plain {
            if self.frozen.learnt() {
                if let Ok(total) = self.frozen.gradient(x, grad, room) {
                    return Ok(total);
                }
            }
            if self.learn(host, x)? {
                return Ok(self.frozen.gradient(x, grad, room)?);
            }
        }
        let total = self.total(host, x)?;
        self.f.plain = true;
        if !total.is_finite() {
            return Ok(total);
        }
        let mut at = x.to_vec();
        for j in 0..x.len() {
            let h = f64::EPSILON.cbrt() * x[j].abs().max(1e-3);
            at[j] = x[j] + h;
            let up = self.total(host, &at).unwrap_or(f64::NAN);
            at[j] = x[j] - h;
            let down = self.total(host, &at).unwrap_or(f64::NAN);
            at[j] = x[j];
            grad[j] = match (up.is_finite(), down.is_finite()) {
                (true, true) => (up - down) / (2.0 * h),
                (true, false) => (up - total) / h,
                (false, true) => (total - down) / h,
                (false, false) => f64::NAN,
            };
        }
        Ok(total)
    }
}
