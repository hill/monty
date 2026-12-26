//! The native half of `fit`. Marquardt's method fits a curve and `descend` a
//! likelihood. Either way each parameter is then held at values further and
//! further from the best while the rest are fitted again, until the fit is
//! too poor to believe. A parameter that can go on for ever without spoiling
//! the fit is one the data say nothing about.

use crate::kernel::{Fault, Function, Layout, Room};
use crate::likelihood::Likelihood;
use crate::plot::scatter_about_zero;
use crate::solve::find::{self, Goal};
use crate::solve::{bounds, within};
use crate::stats::dist::{chi_squared, f as f_tails, t_quantile};
use crate::stats::hypothesis::critical;
use crate::stats::{elements, fail, record};
use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::text::general;
use monty_vm::value::{Col, Object, Record};
use monty_vm::{Cell, Error, Result, Rich, Shown, Table, Value};
use std::any::Any;
use std::rc::Rc;

pub static PACKAGE: Package = Package {
    name: "fit",
    source: include_str!("../packages/fit.mt"),
    through: &[],
    natives: &[
        ("_series", series as NativeFn),
        ("_likelihood", likelihood),
        ("_profile", profile),
        ("_chi_squared_upper", |_, a| Ok(Value::Num(chi_squared(a[0].as_num()?, a[1].as_num()?).1))),
        ("_f_upper", |_, a| Ok(Value::Num(f_tails(a[0].as_num()?, a[1].as_num()?, a[2].as_num()?).1))),
    ],
};

// ── a small singular value decomposition ───────────────────────────────

/// Columns `u` of unit length, their sizes and the turns `v`, so that
/// `a = u * s * v'`. Jacobi's one-sided method keeps the small ones accurate,
/// which is where a parameter that hardly matters shows.
struct Svd {
    u: Vec<Vec<f64>>,
    s: Vec<f64>,
    v: Vec<Vec<f64>>,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn svd(mut u: Vec<Vec<f64>>) -> Svd {
    let n = u.len();
    let mut v: Vec<Vec<f64>> = (0..n).map(|j| (0..n).map(|i| f64::from(i == j)).collect()).collect();
    let turn = |m: &mut Vec<Vec<f64>>, p: usize, q: usize, c: f64, s: f64| {
        let (left, right) = m.split_at_mut(q);
        for (a, b) in left[p].iter_mut().zip(&mut right[0]) {
            (*a, *b) = (c * *a - s * *b, s * *a + c * *b);
        }
    };
    for _ in 0..60 {
        let mut still = true;
        for p in 0..n {
            for q in p + 1..n {
                let (a, b, g) = (dot(&u[p], &u[p]), dot(&u[q], &u[q]), dot(&u[p], &u[q]));
                if g.abs() <= 1e-15 * (a * b).sqrt() || g == 0.0 {
                    continue;
                }
                still = false;
                let z = (b - a) / (2.0 * g);
                let t = z.signum() / (z.abs() + (1.0 + z * z).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                turn(&mut u, p, q, c, c * t);
                turn(&mut v, p, q, c, c * t);
            }
        }
        if still {
            break;
        }
    }
    let s: Vec<f64> = u.iter().map(|c| dot(c, c).sqrt()).collect();
    u.iter_mut().zip(&s).filter(|(_, s)| **s > 0.0).for_each(|(c, s)| c.iter_mut().for_each(|x| *x /= s));
    Svd { u, s, v }
}

// ── problems ───────────────────────────────────────────────────────────

/// What there is to fit. The cost is the summed squares over the spread for a
/// curve, and twice the negative log likelihood otherwise.
enum Kind {
    Curve { f: Box<Function>, y: Vec<f64>, sd: Option<Vec<f64>> },
    Likelihood(Box<Likelihood>),
}

struct Problem {
    kind: Kind,
    low: Vec<f64>,
    high: Vec<f64>,
    names: Vec<String>,
    /// The first error a trial point met.
    error: Option<Error>,
    room: Room<f64>,
}

#[derive(Clone)]
struct Best {
    x: Vec<f64>,
    cost: f64,
    converged: bool,
    trouble: String,
}

/// The singular values below this share of the largest are noise. A slope
/// taken by differences is only good to about ten digits.
fn floor(plain: bool) -> f64 {
    if plain { 1e-7 } else { 1e-12 }
}

impl Problem {
    fn size(&self) -> usize {
        self.names.len()
    }

    fn count(&self) -> usize {
        match &self.kind {
            Kind::Curve { y, .. } => y.len(),
            Kind::Likelihood(l) => l.count(),
        }
    }

    fn plain(&self) -> bool {
        match &self.kind {
            Kind::Curve { f, .. } => f.plain,
            Kind::Likelihood(l) => l.plain(),
        }
    }

    fn note<T>(&mut self, e: Fault) -> Option<T> {
        self.error.get_or_insert(e.error());
        None
    }

    /// What the model leaves over at each point, and the summed squares. None
    /// where the model has no answer.
    fn left(&mut self, host: &mut dyn Host, x: &[f64], slopes: Option<&mut Vec<f64>>) -> Option<(Vec<f64>, f64)> {
        let Kind::Curve { f, y, sd } = &mut self.kind else { return None };
        let mut out = vec![0.0; y.len()];
        let got = match slopes {
            Some(jac) => {
                jac.resize(y.len() * x.len(), 0.0);
                let got = f.slopes(host, x, &mut out, jac);
                if let Some(sd) = sd {
                    jac.chunks_exact_mut(x.len()).zip(sd.iter()).for_each(|(r, s)| r.iter_mut().for_each(|j| *j /= s));
                }
                got.map(|()| jac.iter().all(|j| j.is_finite()))
            }
            None => f.value(host, x, &mut out).map(|()| true),
        };
        match got {
            Ok(true) => {}
            Ok(false) => return None,
            Err(e) => return self.note(e),
        }
        for (i, o) in out.iter_mut().enumerate() {
            *o = (y[i] - *o) / sd.as_ref().map_or(1.0, |s| s[i]);
        }
        let cost = dot(&out, &out);
        cost.is_finite().then_some((out, cost))
    }

    /// The best fit from here, with the parameter `held` left where it is.
    fn search(&mut self, host: &mut dyn Host, from: &[f64], held: Option<usize>, most: usize) -> Result<Option<Best>> {
        if let Kind::Curve { .. } = self.kind {
            return Ok(self.marquardt(host, from, held, most));
        }
        let (mut low, mut high) = (self.low.clone(), self.high.clone());
        if let Some(j) = held {
            (low[j], high[j]) = (from[j], from[j]);
        }
        let mut goal = Unlikely { host, problem: self };
        let mut grad = vec![0.0; from.len()];
        if goal.slopes(from, &mut grad)?.is_none() {
            return Ok(None);
        }
        let found = find::descend(&mut goal, from, &low, &high, most)?;
        Ok(Some(Best { x: found.at, cost: found.value, converged: found.converged, trouble: found.trouble }))
    }

    fn marquardt(&mut self, host: &mut dyn Host, from: &[f64], held: Option<usize>, most: usize) -> Option<Best> {
        let n = from.len();
        let mut x = from.to_vec();
        let mut jac = Vec::new();
        let (mut left, mut cost) = self.left(host, &x, Some(&mut jac))?;
        let whole = match &self.kind {
            Kind::Curve { y, sd: None, .. } => dot(y, y),
            _ => left.len() as f64,
        };
        let mut size = vec![0.0_f64; n];
        let (mut damp, mut worse) = (1e-3, 2.0);
        // How many steps in a row ran into a bound. One wild step should not
        // leave a parameter there, because a zero is often hard to leave.
        let mut pushed = vec![0; n];
        let done = |x, cost, converged, trouble: String| Some(Best { x, cost, converged, trouble });
        // Bates and Watts's relative offset, how much of what is left over
        // the parameters could still explain.
        let settled = if self.plain() { 1e-5 } else { 1e-7 };
        for _ in 0..most {
            let m = left.len();
            let grad: Vec<f64> = (0..n).map(|j| (0..m).map(|i| jac[i * n + j] * left[i]).sum()).collect();
            let stuck = |j: usize| (x[j] <= self.low[j] && grad[j] < 0.0) || (x[j] >= self.high[j] && grad[j] > 0.0);
            let free: Vec<usize> = (0..n).filter(|j| held != Some(*j) && !stuck(*j)).collect();
            let mut columns: Vec<Vec<f64>> = free.iter().map(|j| (0..m).map(|i| jac[i * n + j]).collect()).collect();
            for (c, j) in columns.iter_mut().zip(&free) {
                size[*j] = size[*j].max(dot(c, c).sqrt());
                let s = if size[*j] > 0.0 { size[*j] } else { 1.0 };
                c.iter_mut().for_each(|v| *v /= s);
            }
            let d = svd(columns);
            let most_s = d.s.iter().copied().fold(0.0, f64::max);
            let reach: Vec<f64> = d.u.iter().map(|u| dot(u, &left)).collect();
            let least = floor(self.plain()) * most_s;
            let gain: f64 = (0..free.len()).filter(|k| d.s[*k] > least).map(|k| reach[k] * reach[k]).sum();
            if free.is_empty() || gain <= settled * settled * cost || cost <= 1e-28 * whole {
                return done(x, cost, true, String::new());
            }
            loop {
                let mut next = x.clone();
                let mut expected = 0.0;
                for (a, j) in free.iter().enumerate() {
                    let step: f64 = (0..free.len()).map(|k| d.v[k][a] * d.s[k] * reach[k] / (d.s[k].powi(2) + damp)).sum();
                    let s = if size[*j] > 0.0 { size[*j] } else { 1.0 };
                    let to = x[*j] + step / s;
                    let end = to.max(self.low[*j]).min(self.high[*j]);
                    next[*j] = if end == to || pushed[*j] >= 4 { end } else { x[*j] + 0.9 * (end - x[*j]) };
                }
                for k in 0..free.len() {
                    let keep = damp / (d.s[k].powi(2) + damp);
                    expected += reach[k].powi(2) * (1.0 - keep * keep);
                }
                let tried = if next == x { None } else { self.left(host, &next, None) };
                let better = tried.filter(|(_, c)| *c < cost);
                if let Some((_, c)) = better {
                    let ratio = (cost - c) / expected.max(f64::MIN_POSITIVE);
                    damp *= (1.0 - (2.0 * ratio - 1.0).powi(3)).clamp(0.1, 2.0);
                    damp = damp.max(1e-20);
                    worse = 2.0;
                    let mut slopes = Vec::new();
                    // A point with an answer but no slope is no use to stand on.
                    if let Some((l, c)) = self.left(host, &next, Some(&mut slopes)) {
                        for j in 0..n {
                            let near = |b: f64| (next[j] - b).abs() <= 0.11 * (x[j] - b).abs();
                            pushed[j] = if near(self.low[j]) || near(self.high[j]) { pushed[j] + 1 } else { 0 };
                        }
                        (x, left, cost, jac) = (next, l, c, slopes);
                        break;
                    }
                }
                damp *= worse;
                worse *= 2.0;
                if damp > 1e18 || next == x {
                    // Rounding hides any further gain when the offset is this small.
                    let near = gain <= 1e-6 * cost;
                    let trouble = "no step from where it stopped fits better, though the slopes say one should";
                    return done(x, cost, near, if near { String::new() } else { trouble.into() });
                }
            }
        }
        done(x, cost, false, format!("the fit was still getting better after {most} rounds"))
    }

    /// How fast the cost bends along each pair of parameters, halved, which is
    /// what a normal approximation inverts. Columns are scaled by `size`.
    fn bend(&mut self, host: &mut dyn Host, x: &[f64], spread: f64) -> Option<(Vec<f64>, Svd)> {
        let n = x.len();
        let columns: Vec<Vec<f64>> = match self.kind {
            Kind::Curve { .. } => {
                let mut jac = Vec::new();
                self.left(host, x, Some(&mut jac))?;
                (0..n).map(|j| jac.iter().skip(j).step_by(n).map(|v| v / spread).collect()).collect()
            }
            Kind::Likelihood(_) => {
                let mut goal = Unlikely { host, problem: self };
                let mut rows = vec![vec![0.0; n]; n];
                for j in 0..n {
                    let h = 1e-4 * if x[j] == 0.0 { 1.0 } else { x[j].abs() };
                    let (mut up, mut down) = (vec![0.0; n], vec![0.0; n]);
                    let mut at = x.to_vec();
                    at[j] = x[j] + h;
                    goal.slopes(&at, &mut up).ok()??;
                    at[j] = x[j] - h;
                    goal.slopes(&at, &mut down).ok()??;
                    (0..n).for_each(|i| rows[j][i] = (up[i] - down[i]) / (4.0 * h));
                }
                rows
            }
        };
        let square = matches!(self.kind, Kind::Likelihood(_));
        let size: Vec<f64> = (0..n)
            .map(|j| if square { columns[j][j].abs().sqrt() } else { dot(&columns[j], &columns[j]).sqrt() })
            .map(|s| if s > 0.0 && s.is_finite() { s } else { 1.0 })
            .collect();
        let scaled = columns
            .into_iter()
            .enumerate()
            .map(|(j, c)| {
                let each = |(i, v)| if square { v / size[j] / size[i] } else { v / size[j] };
                c.into_iter().enumerate().map(each).collect()
            })
            .collect();
        let mut d = svd(scaled);
        if square {
            d.s.iter_mut().for_each(|s| *s = s.sqrt());
        }
        Some((size, d))
    }
}

/// The likelihood as something to make small.
struct Unlikely<'a> {
    host: &'a mut dyn Host,
    problem: &'a mut Problem,
}

impl Goal for Unlikely<'_> {
    fn cost(&mut self, x: &[f64]) -> Result<Option<f64>> {
        let mut grad = vec![0.0; x.len()];
        self.slopes(x, &mut grad)
    }

    fn slopes(&mut self, x: &[f64], grad: &mut [f64]) -> Result<Option<f64>> {
        let Problem { kind, room, .. } = &mut *self.problem;
        let Kind::Likelihood(l) = kind else { return Ok(None) };
        match l.gradient(self.host, x, grad, room) {
            Ok(v) if v.is_finite() && grad.iter().all(|g| g.is_finite()) => {
                grad.iter_mut().for_each(|g| *g *= -2.0);
                Ok(Some(-2.0 * v))
            }
            Ok(_) => Ok(None),
            Err(e) => Ok(self.problem.note(e)),
        }
    }
}

// ── intervals ──────────────────────────────────────────────────────────

/// One end of an interval.
#[derive(Clone, Copy, PartialEq)]
enum End {
    At(f64),
    /// A bound came before the fit got poor.
    Bound(f64),
    /// No value in reach spoils the fit.
    Open,
}

enum Walked {
    End(End),
    /// Holding the parameter there made a better fit than the best.
    Better(Best),
}

/// Follows parameter j away from its best value, up or down, until the cost
/// passes `limit`.
fn walk(
    p: &mut Problem,
    host: &mut dyn Host,
    best: &Best,
    j: usize,
    up: bool,
    step: f64,
    limit: f64,
) -> Result<Walked> {
    let way = if up { 1.0 } else { -1.0 };
    let bound = if up { p.high[j] } else { p.low[j] };
    let scale = best.x[j].abs().max(step);
    let (mut inside, mut inside_cost, mut near) = (0.0_f64, best.cost, best.x.clone());
    let mut outside = None;
    let mut reach = step;
    let mut cost_at = |p: &mut Problem, away: f64, near: &[f64]| -> Result<Option<Best>> {
        let mut x = near.to_vec();
        x[j] = best.x[j] + way * away;
        p.search(host, &x, Some(j), 200)
    };
    while outside.is_none() {
        let edge = (bound - best.x[j]) * way;
        let last = reach >= edge;
        let away = reach.min(edge);
        if away <= 0.0 {
            return Ok(Walked::End(End::Bound(bound)));
        }
        match cost_at(p, away, &near)? {
            Some(b) if b.cost < best.cost - 1e-7 * (limit - best.cost) - 1e-10 * best.cost.abs() => {
                return Ok(Walked::Better(b));
            }
            Some(b) if b.cost <= limit => {
                if last {
                    return Ok(Walked::End(End::Bound(bound)));
                }
                (inside, inside_cost, near) = (away, b.cost, b.x);
            }
            Some(b) => outside = Some((away, b.cost)),
            None => outside = Some((away, f64::INFINITY)),
        }
        // A thousand times over, or a million standard errors, is for ever.
        if outside.is_none() && (reach > 1e6 * scale || reach > 1e3 * scale && reach > 30.0 * step) {
            return Ok(Walked::End(End::Open));
        }
        reach *= 2.0;
    }
    let (mut out, mut out_cost) = outside.unwrap_or((inside, limit));
    for _ in 0..60 {
        if (out - inside).abs() <= 1e-5 * out.abs() {
            break;
        }
        // The cost goes as the square of the distance, near enough, so its
        // root is close to a straight line.
        let root = |c: f64| (c - best.cost).max(0.0).sqrt();
        let (a, b, goal) = (root(inside_cost), root(out_cost), root(limit));
        let share = if b.is_finite() && b > a { ((goal - a) / (b - a)).clamp(0.05, 0.95) } else { 0.5 };
        let mid = inside + share * (out - inside);
        match cost_at(p, mid, &near)? {
            Some(b) if b.cost <= limit => {
                let close = limit - b.cost <= 1e-6 * (limit - best.cost);
                (inside, inside_cost, near) = (mid, b.cost, b.x);
                if close {
                    break;
                }
            }
            Some(b) => {
                let close = b.cost - limit <= 1e-6 * (limit - best.cost);
                (out, out_cost) = (mid, b.cost);
                if close {
                    inside = mid;
                    break;
                }
            }
            None => (out, out_cost) = (mid, f64::INFINITY),
        }
    }
    Ok(Walked::End(End::At(best.x[j] + way * inside)))
}

// ── fits ───────────────────────────────────────────────────────────────

/// What a fit was made from, kept so that a profile can be drawn later.
struct Made {
    model: Value,
    data: Value,
    sd: Value,
    likelihood: bool,
    layout: Layout,
    low: Vec<f64>,
    high: Vec<f64>,
    best: Best,
    limit: f64,
    /// The estimate and its ends, for the width a profile should show.
    ends: Vec<(End, End)>,
    steps: Vec<f64>,
}

impl Object for Made {
    fn type_name(&self) -> &str {
        "Fitting"
    }

    /// What went wrong comes first, then the parameters, then the residuals.
    fn rich_holder(&self, fit: &Record) -> Option<Rich> {
        let mut parts = Vec::new();
        let said: Vec<String> =
            fit.get("trouble")?.to_values().ok()?.iter().filter_map(|t| t.as_str().ok().map(String::from)).collect();
        if !said.is_empty() {
            parts.push(("trouble".to_string(), Shown { text: said.join("\n"), rich: None }));
        }
        let mut rows = Vec::new();
        for e in fit.get("estimates")?.to_values().ok()? {
            let Value::Record(e) = e else { return None };
            let num = |name: &str| match e.get(name) {
                Some(Value::Num(x)) => Cell::Text(general(x, 5)),
                _ => Cell::Missing,
            };
            rows.push(vec![Cell::Text(e.get("name")?.as_str().ok()?.into()), num("value"), num("low"), num("high")]);
        }
        let columns = ["parameter", "value", "low", "high"].iter().enumerate().map(|(i, n)| (n.to_string(), i > 0));
        let text = rows
            .iter()
            .map(|r| {
                let cell = |c: &Cell| if let Cell::Text(t) = c { t.clone() } else { "missing".into() };
                format!("{}: {} ({} to {})", cell(&r[0]), cell(&r[1]), cell(&r[2]), cell(&r[3]))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let total = rows.len();
        let table = Table { columns: columns.collect(), rows, total };
        parts.push(("parameters".into(), Shown { text, rich: Some(Rich::Table(table)) }));
        let left = fit.get("residuals")?.to_nums().ok()?;
        if left.len() > 1 {
            let points = left.iter().enumerate().map(|(i, r)| (i as f64, *r)).collect();
            let chart = scatter_about_zero("", "observation", "residual", points);
            let text = format!("{} residuals", left.len());
            parts.push(("residuals".into(), Shown { text, rich: Some(Rich::Chart(chart)) }));
        }
        Some(Rich::Fields(parts))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn problem(
    model: &Value,
    layout: &Layout,
    data: &Value,
    sd: &Value,
    as_likelihood: bool,
    low: &[f64],
    high: &[f64],
) -> Result<Problem> {
    let kind = if as_likelihood {
        Kind::Likelihood(Box::new(Likelihood::new(model, layout, data)?))
    } else {
        let y = crate::stats::nums(data)?;
        let n = y.len();
        let sd = match sd {
            Value::Missing => None,
            v => {
                let sd = crate::stats::nums(v)?;
                if sd.len() != n {
                    return fail(format!("there are {} standard deviations for {n} observations", sd.len()));
                }
                if let Some(s) = sd.iter().find(|s| !(**s > 0.0)) {
                    return fail(format!("a standard deviation has to be above 0, not {s}"));
                }
                Some(sd)
            }
        };
        let into = layout.clone();
        let read = move |v: &Value| {
            let got = elements(v)?;
            if got.len() != n {
                return fail(format!("the model gives {} numbers for {n} observations", got.len()));
            }
            Ok(got)
        };
        let f = Function::new(model, layout.size(), Box::new(move |x| vec![into.build(x)]), Box::new(read));
        Kind::Curve { f: Box::new(f), y, sd }
    };
    let (low, high) = (low.to_vec(), high.to_vec());
    Ok(Problem { kind, low, high, names: layout.names(), error: None, room: Room::default() })
}

fn series(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let [model, data, start, sd, low, high, level, tries, most] = a else { return fail("a fit wants 9 arguments") };
    run(host, (model, data, start), sd, false, (low, high), level, tries, most)
}

fn likelihood(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let [model, data, start, low, high, level, tries, most] = a else { return fail("a fit wants 8 arguments") };
    run(host, (model, data, start), &Value::Missing, true, (low, high), level, tries, most)
}

#[allow(clippy::too_many_arguments)]
fn run(
    host: &mut dyn Host,
    (model, data, start): (&Value, &Value, &Value),
    sd: &Value,
    as_likelihood: bool,
    (low, high): (&Value, &Value),
    level: &Value,
    tries: &Value,
    most: &Value,
) -> Result<Value> {
    if host.tracing() {
        // A fit inside a model being fitted has to be called each time.
        host.random();
    }
    let layout = Layout::of(start);
    let from: Vec<f64> =
        layout.read(start, "the start")?.iter().map(Value::as_num).collect::<Result<_>>()?;
    let n = from.len();
    if n == 0 {
        return fail("the start has no number in it to fit");
    }
    let (low, high) = (bounds(low, &layout, f64::NEG_INFINITY)?, bounds(high, &layout, f64::INFINITY)?);
    let names = layout.names();
    within(&from, &low, &high, &names)?;
    let level = level.as_num()?;
    if !(level > 0.0 && level < 1.0) {
        return fail(format!("a level lies between 0 and 1, not at {level}"));
    }
    let most = most.as_count("the most rounds")?;
    let tries = tries.as_count("the tries")?.max(1);
    let mut p = problem(model, &layout, data, sd, as_likelihood, &low, &high)?;
    let count = p.count();
    let free = count as f64 - n as f64;
    if free < 0.0 || (!as_likelihood && matches!(sd, Value::Missing) && free < 1.0) {
        return fail(format!("{count} observations cannot settle {n} parameters"));
    }

    let mut best: Option<Best> = None;
    for k in 0..tries {
        let at: Vec<f64> = match k {
            0 => from.clone(),
            _ => (0..n).map(|j| elsewhere(host, from[j], low[j], high[j])).collect(),
        };
        let found = p.search(host, &at, None, most)?;
        if let Some(b) = found {
            if best.as_ref().is_none_or(|a| b.cost < a.cost || (!a.converged && b.converged && b.cost <= a.cost)) {
                best = Some(b);
            }
        }
    }
    let Some(mut best) = best else {
        let e = p.error.unwrap_or_else(|| Error::new("the model has no finite answer where the fit starts", 0));
        return Err(e);
    };

    let known_spread = as_likelihood || !matches!(sd, Value::Missing);
    let mut trouble: Vec<String> = Vec::new();
    let mut ends = vec![(End::Open, End::Open); n];
    let mut steps = vec![0.0; n];
    let (mut limit, mut tied) = (best.cost, Vec::new());
    if best.converged {
        // A better fit found on the way moves everything, so it starts again.
        'again: for _ in 0..10 {
            let wide = if known_spread { critical(level) } else { t_quantile(0.5 + level / 2.0, free) };
            let spread = if known_spread { 1.0 } else { (best.cost / free).sqrt() };
            limit = best.cost + (wide * spread).powi(2);
            if limit == best.cost {
                // An exact fit leaves no spread to judge a parameter by.
                limit = best.cost + 1e-24;
            }
            let (se, together) = errors(&mut p, host, &best.x, if spread > 0.0 { spread } else { 1.0 });
            tied = together;
            for j in 0..n {
                let guess = if best.x[j] == 0.0 { 0.1 } else { 0.1 * best.x[j].abs() };
                let step = se[j].map_or(guess, |s| (s * wide).min(1e3 * guess)).max(1e-14 * guess);
                steps[j] = step;
                for up in [false, true] {
                    match walk(&mut p, host, &best, j, up, step, limit)? {
                        Walked::End(e) => *if up { &mut ends[j].1 } else { &mut ends[j].0 } = e,
                        Walked::Better(b) => {
                            best = p.search(host, &b.x, None, most)?.filter(|c| c.cost <= b.cost).unwrap_or(b);
                            continue 'again;
                        }
                    }
                }
            }
            break;
        }
    }
    if !best.converged {
        trouble.push(best.trouble.clone());
    }
    let pinned = |(a, b): &(End, End)| {
        let bounded = |e: &End| matches!(e, End::Bound(_));
        *a != End::Open && *b != End::Open && !(bounded(a) && bounded(b))
    };
    let loose: Vec<usize> = (0..n).filter(|j| best.converged && !pinned(&ends[*j])).collect();
    if !loose.is_empty() {
        let list = |js: &[usize]| js.iter().map(|j| names[*j].as_str()).collect::<Vec<_>>().join(", ");
        trouble.push(format!("the data do not pin down {}", list(&loose)));
        if tied.len() > 1 {
            trouble.push(format!("{} can change together and leave the fit as it is", list(&tied)));
        }
    }

    let good = best.converged && loose.is_empty();
    let estimates = (0..n)
        .map(|j| {
            let sure = best.converged && pinned(&ends[j]);
            let end = |e: End| match e {
                End::At(x) | End::Bound(x) if best.converged => Value::Num(x),
                _ => Value::Missing,
            };
            let value = if sure { Value::Num(best.x[j]) } else { Value::Missing };
            record(
                &["name", "value", "low", "high", "level"],
                vec![Value::str(names[j].as_str()), value, end(ends[j].0), end(ends[j].1), Value::Num(level)],
            )
        })
        .collect();
    let (left, log_likelihood, spread) = match &p.kind {
        Kind::Curve { y, .. } => {
            let (m, y) = (y.len() as f64, y.clone());
            let Kind::Curve { f, .. } = &mut p.kind else { return fail("no curve") };
            let mut out = vec![0.0; y.len()];
            f.value(host, &best.x, &mut out).map_err(Fault::error)?;
            let left: Vec<f64> = y.iter().zip(&out).map(|(y, f)| y - f).collect();
            let half_log_tau = 0.5 * std::f64::consts::TAU.ln();
            let spread = (best.cost / free).sqrt();
            let logs = match sd {
                Value::Missing => -0.5 * m * (1.0 + (best.cost / m).ln()) - m * half_log_tau,
                v => -0.5 * best.cost - crate::stats::nums(v)?.iter().map(|s| s.ln() + half_log_tau).sum::<f64>(),
            };
            (left, logs, Value::Num(spread))
        }
        Kind::Likelihood(_) => (vec![], -0.5 * best.cost, Value::Missing),
    };
    let mean = left.iter().sum::<f64>() / left.len().max(1) as f64;
    let all: f64 = left.iter().map(|x| (x - mean).powi(2)).sum();
    let alike = match all > 0.0 {
        true => Value::Num(left.windows(2).map(|w| (w[0] - mean) * (w[1] - mean)).sum::<f64>() / all),
        false => Value::Missing,
    };
    let reached = layout.build_nums(&best.x);
    let made = Made {
        model: model.clone(),
        data: data.clone(),
        sd: sd.clone(),
        likelihood: as_likelihood,
        layout,
        low,
        high,
        best: best.clone(),
        limit,
        ends,
        steps,
    };
    // The spread of the noise is one more number that was fitted.
    let fitted = n + usize::from(!known_spread);
    Ok(record(
        &[
            "params", "estimates", "converged", "trouble", "reached", "residuals", "autocorrelation", "spread", "log_likelihood", "count",
            "fitted", "cost", "_made",
        ],
        vec![
            if good { reached.clone() } else { Value::Missing },
            Value::list(estimates),
            Value::Bool(best.converged),
            Value::list(trouble.into_iter().map(Value::str).collect()),
            reached,
            Value::Col(Rc::new(Col::Num(Rc::new(left)))),
            alike,
            spread,
            Value::Num(log_likelihood),
            Value::Num(count as f64),
            Value::Num(fitted as f64),
            Value::Num(best.cost),
            Value::object(made),
        ],
    ))
}

/// Another place to start from, within the bounds where there are two.
fn elsewhere(host: &mut dyn Host, x: f64, low: f64, high: f64) -> f64 {
    let u = host.random();
    if low.is_finite() && high.is_finite() {
        return low + u * (high - low);
    }
    let factor = 10f64.powf(2.0 * u - 1.0);
    let x = if x == 0.0 { 2.0 * u - 1.0 } else { x * factor };
    x.max(low).min(high)
}

/// The standard error of each parameter from the bend of the cost, None for
/// one that can move freely, and which parameters move together when any do.
fn errors(p: &mut Problem, host: &mut dyn Host, x: &[f64], spread: f64) -> (Vec<Option<f64>>, Vec<usize>) {
    let n = p.size();
    let Some((size, d)) = p.bend(host, x, spread) else { return (vec![None; n], vec![]) };
    let most = d.s.iter().copied().fold(0.0, f64::max);
    // A second difference holds fewer digits than a slope does.
    let low = if matches!(p.kind, Kind::Likelihood(_)) { 1e-3 } else { floor(p.plain()).max(1e-9) } * most;
    let mut free = vec![false; n];
    let mut square = vec![0.0; n];
    for k in 0..n {
        for j in 0..n {
            let part = d.v[k][j];
            if d.s[k] <= low {
                free[j] |= part.abs() > 0.05;
            } else {
                square[j] += (part / d.s[k]).powi(2);
            }
        }
    }
    let se = (0..n).map(|j| (!free[j]).then(|| square[j].sqrt() / size[j])).collect();
    (se, (0..n).filter(|j| free[*j]).collect())
}

fn profile(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let held = match &a[0] {
        Value::Record(r) => crate::kernel::field(r, "_made", "the fit")?,
        _ => return fail("expected a fit"),
    };
    let made = held.downcast::<Made>()?;
    let (name, points) = (a[1].as_str()?, a[2].as_count("the points")?.clamp(3, 1000));
    let names = made.layout.names();
    let Some(j) = names.iter().position(|n| n == name) else {
        return Err(Error::new(format!("the fit has no parameter '{name}'"), 0).hint(format!("it has {}", names.join(", "))));
    };
    if !made.best.converged {
        return fail("the fit did not converge, so it has no profile");
    }
    let mut p = problem(&made.model, &made.layout, &made.data, &made.sd, made.likelihood, &made.low, &made.high)?;
    let centre = made.best.x[j];
    let far = |e: End, bound: f64, way: f64| {
        let far = match e {
            End::At(x) => centre + 1.5 * (x - centre),
            _ => centre + way * 20.0 * made.steps[j].max(0.1 * centre.abs()),
        };
        if way > 0.0 { far.min(bound) } else { far.max(bound) }
    };
    let (low, high) = (far(made.ends[j].0, made.low[j], -1.0), far(made.ends[j].1, made.high[j], 1.0));
    let at: Vec<f64> = (0..points).map(|i| low + (high - low) * i as f64 / (points - 1) as f64).collect();
    let mut rise = vec![f64::NAN; points];
    let scale = (made.limit - made.best.cost).max(f64::MIN_POSITIVE);
    // Outwards from the best on each side, each fit starting from the last.
    let middle = at.partition_point(|x| *x < centre);
    for order in [(middle..points).collect::<Vec<_>>(), (0..middle).rev().collect()] {
        let mut near = made.best.x.clone();
        for i in order {
            near[j] = at[i];
            if let Some(b) = p.search(host, &near, Some(j), 500)? {
                rise[i] = ((b.cost - made.best.cost) / scale).max(0.0);
                near = b.x;
            }
        }
    }
    let kept: Vec<usize> = (0..points).filter(|i| rise[*i].is_finite()).collect();
    let pick = |v: &[f64]| Value::nums(kept.iter().map(|i| v[*i]).collect());
    Ok(record(&["name", "at", "rise"], vec![Value::str(name), pick(&at), pick(&rise)]))
}
