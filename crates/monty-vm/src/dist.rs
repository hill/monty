//! Distributions: paired samples, and the evidence that weights them.

use crate::machine::{index, Machine};
use crate::native::Host;
use crate::ops::Side;
use crate::text::{general, shortest, sum};
use crate::trace::spoil;
use crate::value::{joined, Col, Dist, DistSamples, Family, Later, Sampler, Shape};
use crate::{Error, Result, Value};
use monty_syntax::ast::BinOp;
use std::cell::OnceCell;
use std::rc::Rc;

/// The 95th percentile of the standard normal.
const Z90: f64 = 1.6448536269514722;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

pub(crate) fn buffer(s: DistSamples) -> Col {
    match s {
        DistSamples::Num(v) => Col::Num(v),
        DistSamples::Bool(v) => Col::Bool(v),
        DistSamples::Any(v) => Col::Any(v),
        DistSamples::Later(_) => unreachable!("a drawn sample is never pending"),
    }
}

/// The product of every factor, or None when nothing weights the samples.
pub(crate) fn weights(d: &Dist) -> Option<Vec<f64>> {
    let (first, rest) = d.factors.split_first()?;
    let mut w = first.1.to_vec();
    for (_, factor) in rest {
        w.iter_mut().zip(factor.iter()).for_each(|(a, b)| *a *= b);
    }
    Some(w)
}

fn total(w: &[f64]) -> Result<f64> {
    let t = sum(w.iter().copied());
    if t <= 0.0 {
        return err("the evidence has zero weight in the sample set");
    }
    Ok(t)
}

type Factors = Vec<(usize, Rc<Vec<f64>>)>;

/// Every observation behind some values, each counted once.
fn joint(parts: &[&Value]) -> (Factors, Option<Rc<str>>) {
    let mut factors: Factors = vec![];
    let mut vias: Vec<Rc<str>> = vec![];
    for part in parts {
        let Value::Dist(d) = part else { continue };
        for f in &d.factors {
            if !factors.iter().any(|(id, _)| *id == f.0) {
                factors.push(f.clone());
            }
        }
        if let Some(via) = &d.via {
            if !vias.contains(via) {
                vias.push(via.clone());
            }
        }
    }
    let via = (!vias.is_empty()).then(|| vias.join(", ").into());
    (factors, via)
}

/// An answer for every sample the evidence allows. The rest carry no weight,
/// now or in anything made from them, so a logarithm of `d | d > 0` is never
/// asked about a value below 0. Their places hold an answer already given.
fn over_live(factors: &Factors, n: usize, f: &mut dyn FnMut(usize) -> Result<Value>) -> Result<Vec<Value>> {
    let live = |i: usize| factors.iter().all(|(_, w)| w[i] > 0.0);
    let Some(first) = (0..n).find(|i| live(*i)) else {
        return err("the evidence has zero weight in the sample set");
    };
    let mut out = vec![f(first)?; n];
    for (i, slot) in out.iter_mut().enumerate().skip(first + 1) {
        if live(i) {
            *slot = f(i)?;
        }
    }
    Ok(out)
}

impl Machine {
    /// Every distribution takes two numbers, its own and the next one for
    /// the factor a condition on it makes.
    fn dist_id(&mut self) -> usize {
        self.dists += 2;
        self.dists
    }

    fn dist(&mut self, samples: DistSamples, factors: Factors, label: Option<String>, via: Option<Rc<str>>) -> Value {
        let id = self.dist_id();
        Value::Dist(Rc::new(Dist { cache: Default::default(), samples, factors, id, label: label.map(Into::into), via }))
    }

    fn later(&mut self, sampler: Sampler, label: Option<String>) -> Value {
        let later = DistSamples::Later(Rc::new(Later { sampler, done: OnceCell::new() }));
        self.dist(later, vec![], label, None)
    }

    pub(crate) fn drawn(&mut self, d: &Dist) -> DistSamples {
        let DistSamples::Later(later) = &d.samples else { return d.samples.clone() };
        if let Some(done) = later.done.get() {
            return done.clone();
        }
        if self.tracing.is_some() {
            spoil();
        }
        if let Sampler::Joint(shape, parts) = &later.sampler {
            let n = self.samples;
            let parts: Vec<Vec<Value>> = parts
                .iter()
                .map(|v| match v {
                    Value::Dist(d) => self.drawn(d).to_values(),
                    v => vec![v.clone(); n],
                })
                .collect();
            let all = (0..n).map(|i| joined(shape.as_ref(), &parts, i)).collect();
            return later.done.get_or_init(|| DistSamples::Any(Rc::new(all))).clone();
        }
        let samples = self.draw_from(&later.sampler, self.samples);
        later.done.get_or_init(|| samples).clone()
    }

    fn draw_from(&mut self, sampler: &Sampler, n: usize) -> DistSamples {
        let rng = &mut self.rng;
        let nums = |v: Vec<f64>| DistSamples::Num(Rc::new(v));
        match sampler {
            Sampler::Gauss(mu, sigma) => nums((0..n).map(|_| rng.gauss(*mu, *sigma)).collect()),
            Sampler::LogNormal(mu, sigma) => nums((0..n).map(|_| rng.normal(*mu, *sigma).exp()).collect()),
            Sampler::Uniform(a, b) => nums((0..n).map(|_| a + (b - a) * rng.random()).collect()),
            Sampler::Bernoulli(p) => DistSamples::Bool(Rc::new((0..n).map(|_| rng.random() < *p).collect())),
            Sampler::Count(chances) => {
                nums((0..n).map(|_| chances.iter().filter(|p| rng.random() < **p).count() as f64).collect())
            }
            Sampler::Same(v) => DistSamples::from(vec![v.clone(); n]),
            Sampler::Family(f, p) => nums((0..n).map(|_| f.draw(p, &mut || rng.random())).collect()),
            Sampler::Joint(..) => unreachable!("its parts were drawn above"),
            Sampler::Choice(options) => {
                DistSamples::from((0..n).map(|_| options[rng.below(options.len())].clone()).collect::<Vec<_>>())
            }
        }
    }

    pub(crate) fn gauss(&mut self, mu: f64, sigma: f64) -> Result<Value> {
        if sigma == 0.0 {
            return Ok(Value::Num(mu));
        }
        if !(sigma > 0.0) {
            return err("gauss wants a spread of 0 or more");
        }
        if mu.is_infinite() || sigma.is_infinite() {
            return err(format!("gauss wants a finite centre and spread, got {} and {}", general(mu, 6), general(sigma, 6)));
        }
        let label = format!("gauss({}, {})", general(mu, 6), general(sigma, 6));
        Ok(self.later(Sampler::Gauss(mu, sigma), Some(label)))
    }

    /// A number or a truth value as the distribution with nothing uncertain.
    pub(crate) fn certain(&mut self, v: &Value) -> Option<Rc<Dist>> {
        match v {
            Value::Dist(d) => Some(d.clone()),
            Value::Num(_) | Value::Bool(_) => {
                let label = self.pretty(v);
                match self.later(Sampler::Same(v.clone()), Some(label)) {
                    Value::Dist(d) => Some(d),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(crate) fn uniform(&mut self, a: f64, b: f64) -> Result<Value> {
        if !(a < b) {
            return err("uniform wants the smaller number first");
        }
        if !(b - a).is_finite() {
            return err(format!("uniform wants a finite interval, got {} to {}", general(a, 6), general(b, 6)));
        }
        let label = format!("uniform({}, {})", general(a, 6), general(b, 6));
        Ok(self.later(Sampler::Uniform(a, b), Some(label)))
    }

    pub(crate) fn bernoulli(&mut self, p: f64) -> Result<Value> {
        if !(0.0..=1.0).contains(&p) {
            return err("bernoulli wants a probability between 0 and 1");
        }
        Ok(self.later(Sampler::Bernoulli(p), Some(format!("bernoulli({p:.2})"))))
    }

    pub(crate) fn family(&mut self, family: &'static dyn Family, params: &[Value]) -> Result<Value> {
        if params.iter().any(|p| matches!(p, Value::Sym(_))) {
            return self.trace_law(Sampler::Family(family, vec![]), params, family.checks());
        }
        let p = params.iter().map(Value::as_num).collect::<Result<Vec<f64>>>()?;
        let named = || family.params().iter().zip(&p);
        for (name, x) in named() {
            if !x.is_finite() {
                return err(format!("{} wants a finite {name}, got {}", family.name(), general(*x, 6)));
            }
        }
        for (i, op, bound) in family.checks() {
            if !crate::trace::holds(*op, p[*i], *bound) {
                let (name, got) = (family.params()[*i], general(p[*i], 6));
                return err(format!("{} wants {name} {} {}, got {got}", family.name(), op.source(), general(*bound, 6)));
            }
        }
        let shown: Vec<String> = p.iter().map(|x| general(*x, 6)).collect();
        let label = format!("{}({})", family.name(), shown.join(", "));
        Ok(self.later(Sampler::Family(family, p), Some(label)))
    }

    /// One distribution over records, or over lists, out of their parts. A
    /// part that is known stays the value it is.
    pub(crate) fn joint(&mut self, v: &Value) -> Value {
        let (shape, parts) = match v {
            Value::Record(r) => (Some(r.shape.clone()), r.values.borrow().clone()),
            Value::List(l) => (None, l.borrow().to_values()),
            v => return v.clone(),
        };
        let parts: Vec<Value> = parts.iter().map(|p| self.joint(p)).collect();
        let (factors, via) = joint(&parts.iter().collect::<Vec<_>>());
        let sampler = Sampler::Joint(shape, parts);
        self.dist(DistSamples::Later(Rc::new(Later { sampler, done: OnceCell::new() })), factors, None, via)
    }

    /// A part of a joint distribution, which is the distribution it was made
    /// from while nothing has conditioned the whole.
    fn dist_part(&mut self, d: &Dist, find: impl Fn(Option<&Rc<Shape>>, usize) -> Option<usize>) -> Option<Value> {
        let DistSamples::Later(later) = &d.samples else { return None };
        let Sampler::Joint(shape, parts) = &later.sampler else { return None };
        match &parts[find(shape.as_ref(), parts.len())?] {
            Value::Dist(p) if p.factors.len() != d.factors.len() => None,
            Value::Dist(p) => Some(Value::Dist(p.clone())),
            v => self.certain(v).map(Value::Dist),
        }
    }

    pub(crate) fn dist_field(&mut self, v: &Value, d: &Dist, name: &str) -> Result<Value> {
        if let Some(part) = self.dist_part(d, |shape, _| shape?.index(name)) {
            return Ok(part);
        }
        self.lift_with(v, None, &mut |m, x, _| m.field(x, name))
    }

    pub(crate) fn dist_item(&mut self, v: &Value, d: &Dist, key: &Value) -> Result<Value> {
        if let Value::Num(_) = key {
            let find = |shape: Option<&Rc<Shape>>, n| if shape.is_none() { index(n, key).ok() } else { None };
            if let Some(part) = self.dist_part(d, find) {
                return Ok(part);
            }
        }
        self.lift_with(v, None, &mut |m, x, _| m.item(x, key))
    }

    /// The probability a calibrated detector claims.
    pub(crate) fn claimed(&mut self, p: f64, via: Rc<str>) -> Result<Value> {
        let later = DistSamples::Later(Rc::new(Later { sampler: Sampler::Bernoulli(p), done: OnceCell::new() }));
        Ok(self.dist(later, vec![], Some(format!("bernoulli({p:.2})")), Some(via)))
    }

    /// How many of some independent claims are right.
    pub(crate) fn tallied(&mut self, chances: Vec<f64>, label: String, via: Rc<str>) -> Value {
        let later = DistSamples::Later(Rc::new(Later { sampler: Sampler::Count(chances), done: OnceCell::new() }));
        self.dist(later, vec![], Some(label), Some(via))
    }

    pub(crate) fn choice(&mut self, options: Vec<Value>) -> Result<Value> {
        if options.is_empty() {
            return err("choice needs a non-empty list");
        }
        Ok(self.later(Sampler::Choice(options), None))
    }

    /// `low to high`, a stated 90% interval. Lognormal when both ends are
    /// positive, because an estimated quantity spreads out on the high side
    /// and never goes below zero.
    pub(crate) fn estimate(&mut self, low: &Value, high: &Value) -> Result<Value> {
        let (Value::Num(low), Value::Num(high)) = (low, high) else {
            return Err(Error::new("'to' wants two numbers", 0).hint("10 to 100"));
        };
        let (low, high) = (*low, *high);
        if !(low < high) {
            return Err(Error::new("'to' wants the smaller number first", 0).hint("10 to 100"));
        }
        let label = format!("{} to {}", general(low, 6), general(high, 6));
        if !(high - low).is_finite() {
            return err(format!("'to' wants a finite interval, got {label}"));
        }
        let sampler = if low > 0.0 {
            Sampler::LogNormal((low.ln() + high.ln()) / 2.0, (high.ln() - low.ln()) / (2.0 * Z90))
        } else {
            Sampler::Gauss((low + high) / 2.0, (high - low) / (2.0 * Z90))
        };
        Ok(self.later(sampler, Some(label)))
    }

    fn side(&mut self, v: &Value) -> Side {
        match v {
            Value::Dist(d) => Side::Many(buffer(self.drawn(d))),
            v => Side::One(v.clone()),
        }
    }

    pub(crate) fn lift2(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<Value> {
        let (x, y) = (self.side(a), self.side(b));
        let samples = self.lift(op, &x, &y)?;
        let (factors, via) = joint(&[a, b]);
        Ok(self.dist(dist_samples(samples), factors, None, via))
    }

    /// The same function over every sample of one or two values.
    pub(crate) fn lift_with(
        &mut self,
        a: &Value,
        b: Option<&Value>,
        f: &mut dyn FnMut(&mut Machine, &Value, &Value) -> Result<Value>,
    ) -> Result<Value> {
        let x = self.side(a);
        let y = b.map_or(Side::One(Value::Nil), |b| self.side(b));
        let n = x.len().or(y.len()).unwrap_or(0);
        let (factors, via) = match b {
            Some(b) => joint(&[a, b]),
            None => joint(&[a]),
        };
        let samples = over_live(&factors, n, &mut |i| f(self, &x.at(i), &y.at(i)))?;
        Ok(self.dist(samples.into(), factors, None, via))
    }

    /// `d.map(f)`, which stays paired with whatever `d` is paired with.
    pub(crate) fn dist_map(&mut self, v: &Value, f: &Value) -> Result<Value> {
        let Value::Dist(_) = v else { return self.call_value(f, std::slice::from_ref(v)) };
        let side = self.side(v);
        let (factors, via) = joint(&[v]);
        let samples = over_live(&factors, side.len().unwrap_or(0), &mut |i| self.call_value(f, &[side.at(i)]))?;
        Ok(self.dist(samples.into(), factors, None, via))
    }

    fn weighted(&mut self, d: &Dist, who: &str) -> Result<(Rc<Vec<f64>>, Vec<f64>)> {
        let DistSamples::Num(s) = self.drawn(d) else {
            return err(format!("{who} wants a numeric distribution"));
        };
        let w = weights(d).unwrap_or_else(|| vec![1.0; s.len()]);
        Ok((s, w))
    }

    pub(crate) fn prob(&mut self, v: &Value) -> Result<f64> {
        if let Value::Bool(b) = v {
            return Ok(if *b { 1.0 } else { 0.0 });
        }
        if let Value::Dist(d) = v {
            if let DistSamples::Bool(s) = self.drawn(d) {
                return Ok(match weights(d) {
                    None => s.iter().filter(|b| **b).count() as f64 / s.len() as f64,
                    Some(w) => sum(w.iter().zip(s.iter()).filter(|(_, b)| **b).map(|(w, _)| *w)) / total(&w)?,
                });
            }
        }
        err("prob wants a boolean-valued distribution, like prob(d > 3)")
    }

    pub(crate) fn mean(&mut self, d: &Dist) -> Result<f64> {
        let (s, w) = self.weighted(d, "mean")?;
        Ok(sum(s.iter().zip(&w).map(|(x, y)| x * y)) / total(&w)?)
    }

    /// The values below which each share of the weight lies, each sample
    /// counted from the middle of its own weight.
    pub(crate) fn quantiles(&mut self, d: &Dist, ps: &[f64]) -> Result<Vec<f64>> {
        let pairs = d.cache.quantiles.get_or_init(|| {
            let (s, w) = self.weighted(d, "quantile")?;
            let whole = total(&w)?;
            let mut pairs: Vec<(f64, f64)> = s.iter().copied().zip(w).filter(|(_, w)| *w > 0.0).collect();
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut run = 0.0;
            for (_, w) in &mut pairs {
                let own = *w;
                *w = (run + own / 2.0) / whole;
                run += own;
            }
            Ok(pairs)
        }).as_ref().map_err(Clone::clone)?;
        let one = |p: &f64| {
            if !(0.0..=1.0).contains(p) {
                return err("quantile wants a share between 0 and 1");
            }
            let i = pairs.partition_point(|(_, at)| at < p);
            Ok(match (i.checked_sub(1).map(|i| pairs[i]), pairs.get(i)) {
                (Some((x, a)), Some((y, b))) => x + (y - x) * (p - a) / (b - a),
                (Some((x, _)), None) => x,
                (None, y) => y.map_or(f64::NAN, |y| y.0),
            })
        };
        ps.iter().map(one).collect()
    }

    pub(crate) fn sd(&mut self, d: &Dist) -> Result<f64> {
        let (s, w) = self.weighted(d, "sd")?;
        let t = total(&w)?;
        let m = sum(s.iter().zip(&w).map(|(x, y)| x * y)) / t;
        Ok((sum(s.iter().zip(&w).map(|(x, y)| y * (x - m).powi(2))) / t).sqrt())
    }

    pub(crate) fn sample(&mut self, d: &Dist) -> Result<Value> {
        if self.tracing.is_some() {
            spoil();
        }
        // One number paired with nothing needs one draw, where a simulation
        // that asks a fresh distribution at every step would make thousands.
        if let (DistSamples::Later(later), true) = (&d.samples, d.factors.is_empty()) {
            if later.done.get().is_none() && !matches!(later.sampler, Sampler::Joint(..)) {
                return Ok(buffer(self.draw_from(&later.sampler, 1)).at(0));
            }
        }
        let s = buffer(self.drawn(d));
        let at = if d.factors.is_empty() {
            self.rng.below(s.len())
        } else {
            let sums = d.cache.cumulative.get_or_init(|| {
                let mut sums = weights(d).expect("at least one factor");
                let mut run = 0.0;
                for w in &mut sums {
                    run += *w;
                    *w = run;
                }
                sums
            });
            let total = sums.last().copied().unwrap_or_default();
            if total <= 0.0 {
                return err("the evidence has zero weight in the sample set");
            }
            let mark = self.rng.random() * total;
            sums.partition_point(|x| *x <= mark).min(sums.len() - 1)
        };
        Ok(s.at(at))
    }

    /// Effective sample size, which falls as evidence concentrates the
    /// weight on a few samples.
    pub(crate) fn ess(&mut self, d: &Dist) -> Result<f64> {
        let Some(w) = weights(d) else { return Ok(buffer(self.drawn(d)).len() as f64) };
        let t = total(&w)?;
        Ok(t * t / sum(w.iter().map(|x| x * x)))
    }

    pub(crate) fn given(&mut self, a: &Value, cond: &Value) -> Result<Value> {
        let (sure, holds) = (self.certain(a), self.certain(cond));
        let (a, cond) = (&sure.map_or(a.clone(), Value::Dist), &holds.map_or(cond.clone(), Value::Dist));
        let evidence = match cond {
            Value::Dist(c) => match self.drawn(c) {
                DistSamples::Bool(s) => Some((c.id + 1, s)),
                _ => None,
            },
            _ => None,
        };
        let (Value::Dist(d), Some((id, s))) = (a, evidence) else {
            return err("given wants a boolean-valued distribution as its condition");
        };
        let (mut factors, _) = joint(&[a, cond]);
        if !factors.iter().any(|(f, _)| *f == id) {
            factors.push((id, Rc::new(s.iter().map(|ok| if *ok { 1.0 } else { 0.0 }).collect())));
        }
        let samples = self.drawn(d);
        let out = self.dist(samples, factors, None, d.via.clone());
        if let Value::Dist(d) = &out {
            total(&weights(d).unwrap_or_default())?;
        }
        Ok(out)
    }

    /// Evidence that `d` was measured as `value` with Gaussian noise. The
    /// noise defaults to a tenth of the prior's spread.
    pub(crate) fn observe(&mut self, d: &Dist, value: f64, noise: Option<f64>) -> Result<Value> {
        let (s, _) = self.weighted(d, "observe")?;
        let noise = match noise {
            Some(n) => n,
            None => self.sd(d)? / 10.0,
        };
        if !(noise > 0.0) {
            return Err(Error::new("observe needs a positive sd", 0).hint("observe(d, 0.3, sd: 0.1)"));
        }
        let w: Vec<f64> = s.iter().map(|x| (-0.5 * ((x - value) / noise).powi(2)).exp()).collect();
        let id = self.dist_id();
        let label = format!("observe({}, sd: {})", general(value, 6), general(noise, 3));
        let samples = DistSamples::Bool(Rc::new(vec![true; w.len()]));
        Ok(self.dist(samples, vec![(id, Rc::new(w))], Some(label), None))
    }

    pub(crate) fn dist_text(&mut self, d: &Dist) -> String {
        let core = match &d.label {
            Some(label) => label.to_string(),
            None => self.describe(d),
        };
        match &d.via {
            Some(via) => format!("{core} via {via}"),
            None => core,
        }
    }

    fn describe(&mut self, d: &Dist) -> String {
        match self.drawn(d) {
            DistSamples::Bool(_) => {
                format!("bernoulli({:.2})", self.prob_of(d))
            }
            DistSamples::Num(_) => {
                let (m, s) = (self.mean(d).unwrap_or(f64::NAN), self.sd(d).unwrap_or(f64::NAN));
                format!("dist(mean {}, sd {})", general(m, 3), general(s, 3))
            }
            other => {
                if let Some(parts) = self.dist_parts(d) {
                    let text: Vec<String> = parts
                        .iter()
                        .take(8)
                        .map(|(name, part)| match name {
                            Some(name) => format!("{name}: {}", self.dist_text(part)),
                            None => self.dist_text(part),
                        })
                        .collect();
                    let more = if parts.len() > 8 { ", ..." } else { "" };
                    let (open, close) = if parts[0].0.is_some() { ("{", "}") } else { ("[", "]") };
                    return format!("dist of {open}{}{more}{close}", text.join(", "));
                }
                let names = self.categories(&buffer(other));
                let more = if names.len() > 4 { ", ..." } else { "" };
                format!("dist over {{{}{more}}}", names[..names.len().min(4)].join(", "))
            }
        }
    }

    /// A distribution over records or lists of one length as one distribution
    /// for each part, with the names of a record.
    pub(crate) fn dist_parts(&mut self, d: &Dist) -> Option<Vec<(Option<String>, Dist)>> {
        let DistSamples::Any(all) = self.drawn(d) else { return None };
        let names: Vec<Option<String>> = match all.first()? {
            Value::Record(r) => r.shape.names.iter().map(|n| Some(n.to_string())).collect(),
            Value::List(_) => vec![None; all[0].to_values().ok()?.len()],
            _ => return None,
        };
        let row = |v: &Value| match v {
            Value::Record(r) => Some(r.values.borrow().clone()),
            Value::List(_) => v.to_values().ok(),
            _ => None,
        };
        let rows = all.iter().map(|v| row(v).filter(|r| r.len() == names.len())).collect::<Option<Vec<_>>>()?;
        if names.is_empty() {
            return None;
        }
        let part = |(i, name): (usize, Option<String>)| {
            let samples: DistSamples = rows.iter().map(|r| r[i].clone()).collect::<Vec<_>>().into();
            (name, Dist { cache: Default::default(), id: d.id, samples, factors: d.factors.clone(), label: None, via: None })
        };
        Some(names.into_iter().enumerate().map(part).collect())
    }

    fn prob_of(&mut self, d: &Dist) -> f64 {
        let Some(w) = weights(d) else {
            let DistSamples::Bool(s) = self.drawn(d) else { return f64::NAN };
            return s.iter().filter(|b| **b).count() as f64 / s.len() as f64;
        };
        let DistSamples::Bool(s) = self.drawn(d) else { return f64::NAN };
        sum(w.iter().zip(s.iter()).filter(|(_, b)| **b).map(|(w, _)| *w)) / sum(w.iter().copied())
    }

    /// How a category reads in a chart. Text goes in single quotes, so that
    /// it stands apart from the chart's own words.
    fn category(&mut self, v: &Value) -> String {
        match v {
            Value::Str(s) => format!("'{}'", s.as_str()),
            Value::Num(n) => shortest(*n),
            v => self.pretty(v),
        }
    }

    fn categories(&mut self, s: &Col) -> Vec<String> {
        let mut names: Vec<String> = s.iter().map(|v| self.category(&v)).collect();
        names.sort();
        names.dedup();
        names
    }

    pub(crate) fn histogram(&mut self, d: &Dist) -> Result<String> {
        const WIDTH: f64 = 40.0;
        let samples = self.drawn(d);
        let s = buffer(samples.clone());
        let w = weights(d).unwrap_or_else(|| vec![1.0; s.len()]);
        let all = total(&w)?;
        let bars: Vec<(String, f64)> = match samples {
            DistSamples::Bool(v) => [false, true]
                .map(|want| {
                    let mass = sum(v.iter().zip(&w).filter(|(b, _)| **b == want).map(|(_, w)| *w));
                    (want.to_string(), mass)
                })
                .to_vec(),
            DistSamples::Num(v) => {
                let mut whole: Vec<f64> = v.to_vec();
                whole.sort_by(f64::total_cmp);
                whole.dedup();
                if whole.len() <= 15 && whole.iter().all(|x| x.fract() == 0.0) {
                    let mass = |k: f64| sum(v.iter().zip(&w).filter(|(x, _)| **x == k).map(|(_, w)| *w));
                    whole.iter().map(|k| (format!("{k:.0}"), mass(*k))).collect()
                } else {
                    // The range is the one that carries the weight, so a
                    // posterior is not one bar in its prior's range.
                    let cutoff = w.iter().copied().fold(0.0, f64::max) * 1e-3;
                    let kept = || v.iter().zip(&w).filter(|(_, w)| **w > cutoff).map(|(x, _)| *x);
                    let (lo, hi) = (kept().fold(f64::INFINITY, f64::min), kept().fold(f64::NEG_INFINITY, f64::max));
                    let span = if hi > lo { hi - lo } else { 1.0 };
                    let mut bins = [0.0; 10];
                    for (x, w) in v.iter().zip(&w) {
                        bins[((x - lo) / span * 10.0).clamp(0.0, 9.0) as usize] += w;
                    }
                    let label = |i: usize| general(lo + span * i as f64 / 10.0, 3);
                    bins.iter().enumerate().map(|(i, mass)| (label(i), *mass)).collect()
                }
            }
            _ => {
                let names: Vec<String> = s.iter().map(|v| self.category(&v)).collect();
                let mut keys = self.categories(&s);
                keys.truncate(15);
                keys.into_iter()
                    .map(|k| {
                        let mass = sum(names.iter().zip(&w).filter(|(n, _)| **n == k).map(|(_, w)| *w));
                        (k, mass)
                    })
                    .collect()
            }
        };
        let top = bars.iter().map(|b| b.1).fold(0.0, f64::max);
        let top = if top > 0.0 { top } else { 1.0 };
        let wide = bars.iter().map(|b| b.0.chars().count()).max().unwrap_or(0);
        let line = |(label, mass): &(String, f64)| {
            let least = if *mass > 0.0 { 1.0 } else { 0.0 };
            let bar = "█".repeat((mass / top * WIDTH).round_ties_even().max(least) as usize);
            format!("{label:>wide$} | {bar} {:.2}", mass / all)
        };
        Ok(bars.iter().map(line).collect::<Vec<_>>().join("\n"))
    }

    pub(crate) fn sample_values(&mut self, d: &Dist) -> Vec<Value> {
        buffer(Host::draw(self, d)).iter().collect()
    }
}

fn dist_samples(c: Col) -> DistSamples {
    match c {
        Col::Num(v) => DistSamples::Num(v),
        Col::Bool(v) => DistSamples::Bool(v),
        Col::Str(v) => DistSamples::Any(Rc::new(v.iter().cloned().map(Value::Str).collect())),
        Col::Any(v) => DistSamples::Any(v),
    }
}
