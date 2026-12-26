//! The native half of `infer`. The chains run on threads of their own from
//! tapes of the model. When one meets a way through the model that no tape
//! covers, the thread that owns the program records it.

pub mod check;
pub mod nuts;

use crate::families::{known, no_density, Kind, NATIVES};
use crate::kernel::{Layout, Room};
use crate::likelihood::{Frozen, Likelihood};
use crate::stats::{elements, fail, record};
use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::text::general;
use monty_vm::value::{Dist, DistSamples, Object, Record, Sampler};
use monty_vm::{check_interrupt, Cell, Error, Result, Rich, Shown, Table, Value};
use nuts::{Chain, Halt, Options, Random, Target};
use std::any::Any;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, RwLock};
use std::time::Duration;

pub static PACKAGE: Package = Package {
    name: "infer",
    source: include_str!("../packages/infer.mt"),
    through: &[],
    natives: &{
        const OWN: &[(&str, NativeFn)] = &[
            ("_posterior", posterior as NativeFn),
            ("_posterior_from", posterior_from),
            ("predictive", predictive),
            ("loo", loo),
        ];
        let mut all = [OWN[0]; NATIVES.len() + 4];
        let mut i = 0;
        while i < all.len() {
            all[i] = if i < OWN.len() { OWN[i] } else { NATIVES[i - OWN.len()] };
            i += 1;
        }
        all
    },
};

// ── priors ─────────────────────────────────────────────────────────────

/// How an unbounded number becomes a parameter within its prior's range, set
/// so that the prior is about a standard normal.
#[derive(Clone, Copy)]
enum Shape {
    Free,
    Above(f64),
    Between(f64, f64),
}

struct Prior {
    kind: Kind,
    params: Vec<f64>,
    shape: Shape,
    middle: f64,
    width: f64,
}

impl Prior {
    fn new(host: &mut dyn Host, name: &str, v: &Value) -> Result<Prior> {
        let Some((kind, params)) = known(v) else { return Err(no_density(&format!("the prior on {name}"))) };
        if kind.counts() {
            return Err(Error::new(format!("the prior on {name} takes whole numbers only, which a chain cannot move along"), 0)
                .hint("sum over its values in the likelihood, or give it a continuous prior"));
        }
        let params = params.iter().map(Value::as_num).collect::<Result<Vec<f64>>>()?;
        let shape = match kind.support(&params) {
            (a, b) if a.is_finite() && b.is_finite() => Shape::Between(a, b),
            (a, _) if a.is_finite() => Shape::Above(a),
            _ => Shape::Free,
        };
        let mut prior = Prior { kind, params, shape, middle: 0.0, width: 1.0 };
        let mut draws: Vec<f64> = (0..400)
            .map(|_| prior.kind.draw(&prior.params, &mut || host.random()))
            .map(|x| match shape {
                Shape::Free => x,
                Shape::Above(a) => (x - a).ln(),
                Shape::Between(a, b) => ((x - a) / (b - x)).ln(),
            })
            .filter(|u| u.is_finite())
            .collect();
        draws.sort_by(f64::total_cmp);
        if draws.len() > 100 {
            let at = |q: f64| draws[(q * draws.len() as f64) as usize];
            let width = (at(0.75) - at(0.25)) / 1.349;
            if width > 0.0 {
                (prior.middle, prior.width) = (at(0.5), width);
            }
        }
        Ok(prior)
    }

    /// The parameter, its slope along u, the log of that slope, and how fast
    /// that log changes.
    fn at(&self, u: f64) -> (f64, f64, f64, f64) {
        let v = self.middle + self.width * u;
        match self.shape {
            Shape::Free => (v, self.width, 0.0, 0.0),
            Shape::Above(a) => (a + v.exp(), self.width * v.exp(), v, self.width),
            Shape::Between(a, b) => {
                let s = 1.0 / (1.0 + (-v).exp());
                let log = -(-v).exp().ln_1p() - v.exp().ln_1p();
                (a + (b - a) * s, (b - a) * s * (1.0 - s) * self.width, log, self.width * (1.0 - 2.0 * s))
            }
        }
    }
}

/// The parts of a distribution over records, in the order their numbers have.
fn parts(v: &Value, name: &str, out: &mut Vec<(String, Value)>) -> Result<Layout> {
    if let Value::Dist(d) = v {
        if !d.factors.is_empty() {
            return Err(Error::new("the priors have been conditioned, which leaves them only samples", 0)
                .hint("give the priors as they were, and put the evidence in the model"));
        }
        if let DistSamples::Later(later) = &d.samples {
            if let Sampler::Joint(shape, values) = &later.sampler {
                let mut layouts = Vec::new();
                for (i, v) in values.iter().enumerate() {
                    let name = match shape {
                        Some(s) if name.is_empty() => s.names[i].to_string(),
                        Some(s) => format!("{name}.{}", s.names[i]),
                        None => format!("{name}[{i}]"),
                    };
                    layouts.push(parts(v, &name, out)?);
                }
                return Ok(match shape {
                    Some(s) => Layout::Record(s.clone(), layouts),
                    None => Layout::List(layouts),
                });
            }
        }
        out.push((if name.is_empty() { "value".into() } else { name.into() }, v.clone()));
        return Ok(Layout::Num);
    }
    Ok(Layout::Fixed(v.clone()))
}

struct Priors {
    each: Vec<Prior>,
    names: Vec<String>,
    layout: Layout,
}

impl Priors {
    fn new(host: &mut dyn Host, v: &Value) -> Result<Priors> {
        let mut found = Vec::new();
        let layout = parts(v, "", &mut found)?;
        if found.is_empty() {
            return fail("no parameter has a prior, so there is nothing to learn");
        }
        let each = found.iter().map(|(n, v)| Prior::new(host, n, v)).collect::<Result<_>>()?;
        Ok(Priors { each, names: found.into_iter().map(|f| f.0).collect(), layout })
    }

    fn params(&self, u: &[f64]) -> Vec<f64> {
        place(&self.each, u)
    }
}

fn place(priors: &[Prior], u: &[f64]) -> Vec<f64> {
    priors.iter().zip(u).map(|(p, u)| p.at(*u).0).collect()
}

/// The log posterior along u, given how to ask for the likelihood.
fn density(
    priors: &[Prior],
    u: &[f64],
    grad: &mut [f64],
    likelihood: impl FnOnce(&[f64], &mut [f64]) -> std::result::Result<Option<f64>, Halt>,
) -> std::result::Result<Option<f64>, Halt> {
    let x = place(priors, u);
    let mut total: f64 = priors.iter().zip(&x).map(|(p, x)| p.kind.log_density(*x, &p.params)).sum();
    if !total.is_finite() || x.iter().any(|x| !x.is_finite()) {
        return Ok(None);
    }
    let mut slopes = vec![0.0; x.len()];
    let Some(log) = likelihood(&x, &mut slopes)?.filter(|l| l.is_finite()) else { return Ok(None) };
    let mut room = [0.0; 8];
    for (i, p) in priors.iter().enumerate() {
        let (_, dx, bend, dbend) = p.at(u[i]);
        p.kind.slopes(x[i], &p.params, &mut room[..=p.params.len()]);
        total += bend;
        grad[i] = (slopes[i] + room[0]) * dx + dbend;
    }
    let good = grad.iter().all(|g| g.is_finite());
    Ok(good.then_some(total + log))
}

// ── chains ─────────────────────────────────────────────────────────────

enum Reply {
    Again,
    /// The model has no answer there.
    Nowhere,
    Plain,
    Stop,
}

type Asked = (Vec<f64>, mpsc::Sender<Reply>);

/// A chain's view of the posterior from another thread.
struct Away<'a> {
    priors: &'a [Prior],
    model: &'a RwLock<Frozen>,
    ask: mpsc::Sender<Asked>,
    stop: &'a AtomicBool,
    room: Room<f64>,
}

impl Target for Away<'_> {
    fn density(&mut self, u: &[f64], grad: &mut [f64]) -> std::result::Result<Option<f64>, Halt> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Halt::Stopped);
        }
        let (model, room, ask) = (self.model, &mut self.room, &self.ask);
        density(self.priors, u, grad, |x, slopes| {
            for _ in 0..20 {
                if let Ok(frozen) = model.read() {
                    if let Ok(total) = frozen.gradient(x, slopes, room) {
                        return Ok(Some(total));
                    }
                }
                let (reply, answer) = mpsc::channel();
                if ask.send((x.to_vec(), reply)).is_err() {
                    return Err(Halt::Stopped);
                }
                match answer.recv() {
                    Ok(Reply::Again) => {}
                    Ok(Reply::Nowhere) => return Ok(None),
                    Ok(Reply::Plain) => return Err(Halt::Plain),
                    Ok(Reply::Stop) | Err(_) => return Err(Halt::Stopped),
                }
            }
            Err(Halt::Plain)
        })
    }
}

/// A chain's view when every density is a call to the model.
struct Here<'a, 'h> {
    priors: &'a [Prior],
    host: &'h mut dyn Host,
    model: &'a mut Likelihood,
    errors: &'a mut Errors,
    room: Room<f64>,
}

#[derive(Default)]
struct Errors {
    first: Option<Error>,
    count: usize,
    stopped: Option<Error>,
}

impl Target for Here<'_, '_> {
    fn density(&mut self, u: &[f64], grad: &mut [f64]) -> std::result::Result<Option<f64>, Halt> {
        if let Err(e) = check_interrupt() {
            self.errors.stopped = Some(e);
            return Err(Halt::Stopped);
        }
        let Here { priors, host, model, errors, room } = self;
        density(priors, u, grad, |x, slopes| match model.gradient(*host, x, slopes, room) {
            Ok(total) => Ok(Some(total)),
            Err(e) => {
                errors.count += 1;
                errors.first.get_or_insert(e.error());
                Ok(None)
            }
        })
    }
}

fn run(
    host: &mut dyn Host,
    priors: &[Prior],
    model: &mut Likelihood,
    o: Options,
    chains: usize,
    errors: &mut Errors,
) -> Result<Vec<Chain>> {
    // Fifty-three bits are all that the program's generator gives.
    let seeds: Vec<u64> = (0..chains).map(|_| (host.random() * (1_u64 << 53) as f64) as u64).collect();
    let n = priors.len();
    let mut done: Vec<std::result::Result<Chain, Halt>> = Vec::new();
    // Any place with a tape will do to begin with. The chains ask for others.
    let mut look = Random::new(seeds[0]);
    let start = (0..50).any(|_| {
        let u: Vec<f64> = (0..n).map(|_| 2.0 * look.uniform() - 1.0).collect();
        model.learn(host, &place(priors, &u)).unwrap_or(false)
    });
    // A browser has no threads. The chains then take turns, each with the
    // same draws that it would have made on one.
    if start && cfg!(feature = "native") {
        done = away(host, priors, model, o, &seeds, errors)?;
    }
    if done.is_empty() || done.iter().any(|d| matches!(d, Err(Halt::Plain))) {
        done.clear();
        for seed in &seeds {
            let mut here = Here { priors, host, model, errors, room: Room::default() };
            done.push(nuts::chain(&mut here, n, o, *seed));
        }
    }
    if let Some(e) = errors.stopped.take() {
        return Err(e);
    }
    done.into_iter()
        .map(|d| {
            d.map_err(|_| match errors.first.take() {
                Some(e) => e,
                None => Error::new("what was seen is impossible under the model everywhere the priors reach", 0)
                    .hint("look at `infer.predictive(priors, model)`, which should be able to give it"),
            })
        })
        .collect()
}

fn away(
    host: &mut dyn Host,
    priors: &[Prior],
    model: &mut Likelihood,
    o: Options,
    seeds: &[u64],
    errors: &mut Errors,
) -> Result<Vec<std::result::Result<Chain, Halt>>> {
    let shared = RwLock::new(std::mem::replace(&mut model.frozen, Frozen::empty()));
    let stop = AtomicBool::new(false);
    let (ask, asked) = mpsc::channel::<Asked>();
    let done = std::thread::scope(|s| {
        let running: Vec<_> = seeds
            .iter()
            .map(|seed| {
                let (ask, shared, stop) = (ask.clone(), &shared, &stop);
                s.spawn(move || {
                    let mut target = Away { priors, model: shared, ask, stop, room: Room::default() };
                    let done = nuts::chain(&mut target, priors.len(), o, *seed);
                    if matches!(done, Err(Halt::Plain)) {
                        stop.store(true, Ordering::Relaxed);
                    }
                    done
                })
            })
            .collect();
        drop(ask);
        loop {
            match asked.recv_timeout(Duration::from_millis(20)) {
                Ok((x, reply)) => {
                    let answer = if stop.load(Ordering::Relaxed) {
                        Reply::Stop
                    } else if let Ok(mut frozen) = shared.write() {
                        std::mem::swap(&mut model.frozen, &mut frozen);
                        let answer = teach(host, model, &x, errors);
                        std::mem::swap(&mut model.frozen, &mut frozen);
                        answer
                    } else {
                        Reply::Stop
                    };
                    // A chain that has gone needs no answer.
                    let _ = reply.send(answer);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Err(e) = check_interrupt() {
                        errors.stopped.get_or_insert(e);
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        running.into_iter().map(|r| r.join().unwrap_or(Err(Halt::Stopped))).collect()
    });
    if let Ok(frozen) = shared.into_inner() {
        model.frozen = frozen;
    }
    Ok(done)
}

fn teach(host: &mut dyn Host, model: &mut Likelihood, x: &[f64], errors: &mut Errors) -> Reply {
    if let Ok(true) = model.learn(host, x) {
        return Reply::Again;
    }
    match model.total(host, x) {
        Ok(total) if total.is_finite() => Reply::Plain,
        Ok(_) => Reply::Nowhere,
        Err(e) => {
            errors.count += 1;
            errors.first.get_or_insert(e);
            Reply::Nowhere
        }
    }
}

// ── results ────────────────────────────────────────────────────────────

/// What a posterior was made from, kept for `loo`.
struct Made {
    model: Model,
    layout: Layout,
    /// The parameters at each draw, chain by chain.
    draws: Vec<Vec<Vec<f64>>>,
}

#[derive(Clone)]
enum Model {
    Laws(Value, Value),
    Logs(Value, usize),
}

impl Model {
    fn likelihood(&self, layout: &Layout) -> Result<Likelihood> {
        match self {
            Model::Laws(f, seen) => Likelihood::new(f, layout, seen),
            Model::Logs(f, count) => Ok(Likelihood::itself(f, layout, *count)),
        }
    }
}

impl Object for Made {
    fn type_name(&self) -> &str {
        "Chains"
    }

    fn rich_holder(&self, whole: &Record) -> Option<Rich> {
        let mut out = Vec::new();
        let said: Vec<String> =
            whole.get("trouble")?.to_values().ok()?.iter().filter_map(|t| t.as_str().ok().map(String::from)).collect();
        if !said.is_empty() {
            out.push(("trouble".to_string(), Shown { text: said.join("\n"), rich: None }));
        }
        let rows = whole.get("summary")?.to_values().ok()?;
        let names = ["name", "mean", "sd", "low", "high", "rhat", "bulk", "tail"];
        let cells = |r: &Value| -> Option<Vec<Cell>> {
            let Value::Record(r) = r else { return None };
            let cell = |n: &&str| match r.get(n)? {
                Value::Num(x) if *n == "rhat" => Some(Cell::Text(format!("{x:.3}"))),
                Value::Num(x) if *n == "bulk" || *n == "tail" => Some(Cell::Text(format!("{x:.0}"))),
                Value::Num(x) => Some(Cell::Text(general(x, 4))),
                Value::Str(s) => Some(Cell::Text(s.as_str().into())),
                _ => Some(Cell::Missing),
            };
            names.iter().map(cell).collect()
        };
        let rows = rows.iter().map(cells).collect::<Option<Vec<_>>>()?;
        let columns = names.iter().enumerate().map(|(i, n)| (n.to_string(), i > 0)).collect();
        let (total, text) = (rows.len(), format!("{} parameters", rows.len()));
        out.push(("parameters".into(), Shown { text, rich: Some(Rich::Table(Table { columns, rows, total })) }));
        Some(Rich::Fields(out))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn samples(all: Vec<Value>) -> Value {
    let all = Rc::new(all);
    Value::Dist(Rc::new(Dist {
        // The buffer lives as long as the distribution, so its address is an
        // identity no other living one shares.
        id: Rc::as_ptr(&all) as usize,
        samples: DistSamples::Any(all),
        factors: Vec::new(),
        label: None,
        via: None,
    }))
}

struct Asking {
    chains: usize,
    options: Options,
}

fn asking(a: &[Value]) -> Result<Asking> {
    let chains = a[0].as_count("the chains")?;
    let draws = a[1].as_count("the draws")?;
    let warmup = a[2].as_count("the warm-up")?;
    let target = a[3].as_num()?;
    if !(2..=64).contains(&chains) {
        return fail(format!("it takes 2 to 64 chains to see whether they agree, not {chains}"));
    }
    if !(100..=1_000_000).contains(&draws) || !(100..=1_000_000).contains(&warmup) {
        return fail("the draws and the warm-up each go from 100 to 1000000 a chain");
    }
    if !(target > 0.0 && target < 1.0) {
        return fail(format!("the acceptance to aim at lies between 0 and 1, not at {target}"));
    }
    Ok(Asking { chains, options: Options { warmup, draws, target } })
}

fn posterior(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let priors = Priors::new(host, &a[0])?;
    learn(host, priors, Model::Laws(a[1].clone(), a[2].clone()), asking(&a[3..])?)
}

fn posterior_from(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let priors = Priors::new(host, &a[0])?;
    let middle = priors.layout.build_nums(&priors.params(&vec![0.0; priors.each.len()]));
    let count = elements(&host.call(&a[1], &[middle])?)?.len();
    if count == 0 {
        return fail("the model gives no log density");
    }
    learn(host, priors, Model::Logs(a[1].clone(), count), asking(&a[2..])?)
}

fn learn(host: &mut dyn Host, priors: Priors, model: Model, mut ask: Asking) -> Result<Value> {
    if host.tracing() {
        host.random();
    }
    let want = host.samples();
    ask.options.draws = ask.options.draws.max(want.div_ceil(ask.chains));
    let mut likelihood = model.likelihood(&priors.layout)?;
    let mut errors = Errors::default();
    let chains = run(host, &priors.each, &mut likelihood, ask.options, ask.chains, &mut errors)?;
    let draws: Vec<Vec<Vec<f64>>> =
        chains.iter().map(|c| c.draws.iter().map(|u| priors.params(u)).collect()).collect();

    let total = ask.chains * ask.options.draws;
    let enough = 100.0 * ask.chains as f64;
    let mut trouble = Vec::new();
    let (mut apart, mut close, mut few, mut scarce) = (vec![], vec![], vec![], vec![]);
    let mut health = Vec::new();
    for (j, name) in priors.names.iter().enumerate() {
        let one: Vec<Vec<f64>> = draws.iter().map(|c| c.iter().map(|d| d[j]).collect()).collect();
        let (rhat, bulk, tail) = (check::rhat(&one), check::bulk(&one), check::tail(&one));
        if !(rhat <= 1.05) {
            apart.push(name.as_str());
        } else if rhat > 1.01 {
            close.push(name.as_str());
        }
        let least = bulk.min(tail);
        if !(least >= enough / 4.0) {
            few.push(name.as_str());
        } else if least < enough {
            scarce.push(name.as_str());
        }
        health.push((one.concat(), rhat, bulk, tail));
    }
    let diverged: usize = chains.iter().map(|c| c.divergences).sum();
    let often = diverged * 100 > total;
    let mixed = apart.is_empty() && few.is_empty() && !often;
    if !apart.is_empty() {
        trouble.push(format!("the chains disagree about {}, so they have not found the posterior", apart.join(", ")));
    }
    if !few.is_empty() {
        trouble.push(format!("the draws of {} hang together so much that they tell very little", few.join(", ")));
    }
    if diverged > 0 {
        trouble.push(format!(
            "{diverged} of {total} draws diverged, so part of the posterior may be missing. A target nearer 1 or \
             parameters written another way can help"
        ));
    }
    if !close.is_empty() {
        trouble.push(format!("the chains agree only roughly about {}. Take more draws", close.join(", ")));
    }
    if !scarce.is_empty() {
        trouble.push(format!("fewer than {enough} independent draws are behind {}. Take more", scarce.join(", ")));
    }
    let slow = chains.iter().filter(|c| c.energy_fraction() < 0.3).count();
    if slow > 0 {
        trouble.push(format!("{slow} of {} chains move slowly between energies, so the tails are poorly known", ask.chains));
    }
    let long: usize = chains.iter().map(|c| c.longest).sum();
    if long * 100 > total {
        trouble.push(format!("{long} of {total} draws stopped at the longest path allowed, which is slow but not wrong"));
    }
    if errors.count > 0 {
        let why = errors.first.map_or_else(String::new, |e| format!(" The first was: {}", e.message));
        trouble.push(format!("the model stopped with an error at {} places the chains tried.{why}", errors.count));
    }

    let summary = priors
        .names
        .iter()
        .zip(health)
        .map(|(name, (all, rhat, bulk, tail))| {
            let ordered = crate::stats::describe::sorted(&all);
            let sure = |x: f64| if mixed { Value::Num(x) } else { Value::Missing };
            let at = |q: f64| sure(crate::stats::describe::quantile_sorted(&ordered, q));
            record(
                &["name", "mean", "sd", "low", "high", "rhat", "bulk", "tail"],
                vec![
                    Value::str(name.as_str()),
                    sure(crate::stats::describe::mean(&all)),
                    sure(crate::stats::describe::sd(&all)),
                    at(0.025),
                    at(0.975),
                    Value::Num(rhat),
                    Value::Num(bulk),
                    Value::Num(tail),
                ],
            )
        })
        .collect();

    // Shuffled, so that a sample says nothing about its neighbours, then
    // evenly many as every other distribution has.
    let mut order: Vec<usize> = (0..total).collect();
    for i in (1..total).rev() {
        order.swap(i, (host.random() * (i + 1) as f64) as usize);
    }
    let m = ask.options.draws;
    let picked = order[..want].iter().map(|i| priors.layout.build_nums(&draws[i / m][i % m])).collect();
    let joint = samples(picked);
    let made = Made { model, layout: priors.layout, draws };
    Ok(record(
        &["params", "mixed", "trouble", "summary", "divergences", "draws", "unchecked", "_made"],
        vec![
            if mixed { joint.clone() } else { Value::Missing },
            Value::Bool(mixed),
            Value::list(trouble.into_iter().map(Value::str).collect()),
            Value::list(summary),
            Value::Num(diverged as f64),
            Value::Num(total as f64),
            joint,
            Value::object(made),
        ],
    ))
}

// ── predictions ────────────────────────────────────────────────────────

fn predictive(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let Value::Dist(params) = &a[0] else { return fail("expected a distribution of parameters") };
    if !params.factors.is_empty() {
        return fail("a prediction needs parameters that no `|` has conditioned");
    }
    let each = host.draw(params).to_values();
    let mut out = Vec::with_capacity(each.len());
    for (i, p) in each.iter().enumerate() {
        check_interrupt()?;
        let laws = elements(&host.call(&a[1], std::slice::from_ref(p))?)?;
        let mut row = Vec::with_capacity(laws.len());
        for law in laws {
            row.push(match known(&law) {
                Some((kind, params)) => {
                    let params = params.iter().map(Value::as_num).collect::<Result<Vec<f64>>>()?;
                    let x = kind.draw(&params, &mut || host.random());
                    if kind.name() == "bernoulli" { Value::Bool(x == 1.0) } else { Value::Num(x) }
                }
                None => match &law {
                    Value::Dist(d) if d.factors.is_empty() => host.draw(d).to_values().swap_remove(i),
                    Value::Dist(_) => return fail("the model gives a conditioned distribution, which has no draws"),
                    v => v.clone(),
                },
            });
        }
        out.push(Value::list(row));
    }
    Ok(samples(out))
}

fn loo(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let held = match &a[0] {
        Value::Record(r) => crate::kernel::field(r, "_made", "the posterior")?,
        _ => return fail("expected a posterior"),
    };
    if let Value::Record(r) = &a[0] {
        if !matches!(r.get("mixed"), Some(Value::Bool(true))) {
            return fail("the chains did not mix, so they cannot say how well the model predicts");
        }
    }
    let made = held.downcast::<Made>()?;
    let mut model = made.model.likelihood(&made.layout)?;
    let mut room = Room::default();
    // logs[observation][chain][draw]
    let mut logs: Vec<Vec<Vec<f64>>> = Vec::new();
    for (c, chain) in made.draws.iter().enumerate() {
        for x in chain {
            check_interrupt()?;
            let mut taped = model.frozen.learnt().then(|| model.frozen.pointwise(x, &mut room).ok()).flatten();
            if taped.is_none() && !model.plain() && model.learn(host, x)? {
                taped = model.frozen.pointwise(x, &mut room).ok();
            }
            let each = match taped {
                Some(each) => each,
                None => model.pointwise(host, x)?,
            };
            logs.resize_with(each.len(), || vec![Vec::with_capacity(chain.len()); made.draws.len()]);
            each.iter().zip(&mut logs).for_each(|(l, into)| into[c].push(*l));
        }
    }
    let total = made.draws.iter().map(Vec::len).sum::<usize>() as f64;
    let (mut elpd, mut ks, mut lost) = (Vec::new(), Vec::new(), 0.0);
    for each in &logs {
        let all = each.concat();
        let top = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let odds: Vec<Vec<f64>> = each.iter().map(|c| c.iter().map(|l| (l - top).exp()).collect()).collect();
        let left = check::leave_out(&all, check::share(&odds));
        lost += check::log_sum(&all) - total.ln() - left.elpd;
        elpd.push(left.elpd);
        ks.push(left.k);
    }
    let n = elpd.len() as f64;
    let sum: f64 = elpd.iter().sum();
    let var = elpd.iter().map(|e| (e - sum / n).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
    let most = (1.0 - 1.0 / total.log10()).min(0.7);
    let bad = ks.iter().filter(|k| **k > most).count();
    let mut trouble = Vec::new();
    if bad > 0 {
        trouble.push(Value::str(format!(
            "{bad} of {n} observations move the posterior too much for this to stand in for leaving them out"
        )));
    }
    Ok(record(
        &["elpd", "se", "effective", "each", "k", "trouble"],
        vec![
            Value::Num(sum),
            Value::Num((n * var).sqrt()),
            Value::Num(lost),
            column(elpd),
            column(ks),
            Value::list(trouble),
        ],
    ))
}

fn column(x: Vec<f64>) -> Value {
    Value::Col(Rc::new(monty_vm::value::Col::Num(Rc::new(x))))
}
