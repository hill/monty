//! The no-U-turn sampler of Hoffman and Gelman, with Betancourt's multinomial
//! choice of the next draw and Stan's warm-up.

use crate::stats::dist::normal_quantile;

/// Why a chain ended before it was done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Halt {
    /// Only calls to the model can answer, so the chain has to start again.
    Plain,
    /// Nothing near any start has a finite density.
    NoStart,
    Stopped,
}

pub trait Target {
    /// The log density and its slopes. None where there is none.
    fn density(&mut self, q: &[f64], grad: &mut [f64]) -> Result<Option<f64>, Halt>;
}

/// Blackman and Vigna's xoshiro256++. Each chain has one of its own, so what a
/// chain draws does not depend on how fast the others go.
pub struct Random([u64; 4]);

impl Random {
    pub fn new(seed: u64) -> Random {
        let mut z = seed;
        Random(std::array::from_fn(|_| {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^ (x >> 31)
        }))
    }

    pub fn uniform(&mut self) -> f64 {
        let s = &mut self.0;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        (out >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        normal_quantile(self.uniform().max(f64::EPSILON / 4.0))
    }
}

#[derive(Clone, Copy)]
pub struct Options {
    pub warmup: usize,
    pub draws: usize,
    /// The acceptance that the step size aims at.
    pub target: f64,
}

pub struct Chain {
    pub draws: Vec<Vec<f64>>,
    pub divergences: usize,
    /// Draws whose path was cut short by its length.
    pub longest: usize,
    energies: Vec<f64>,
}

impl Chain {
    /// How well the momentum lets the chain move between energies. Below 0.3
    /// it explores the tails slowly.
    pub fn energy_fraction(&self) -> f64 {
        let n = self.energies.len() as f64;
        let mean = self.energies.iter().sum::<f64>() / n;
        let all: f64 = self.energies.iter().map(|e| (e - mean).powi(2)).sum();
        self.energies.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f64>() / all
    }
}

const DEEPEST: usize = 10;
/// An energy this far off means that the path has left the surface.
const LOST: f64 = 1000.0;
/// More unknowns than this and a full matrix costs more than it saves.
const DENSE: usize = 40;

/// The covariance that shapes the momentum, with the factor that draws it.
struct Metric {
    n: usize,
    cov: Vec<f64>,
    /// Lower Cholesky factor of `cov`, or nothing for a diagonal one.
    factor: Option<Vec<f64>>,
}

impl Metric {
    fn unit(n: usize) -> Metric {
        Metric { n, cov: vec![1.0; n], factor: None }
    }

    fn learn(draws: &[Vec<f64>]) -> Metric {
        let (n, m) = (draws[0].len(), draws.len() as f64);
        let mean: Vec<f64> = (0..n).map(|i| draws.iter().map(|d| d[i]).sum::<f64>() / m).collect();
        let cov = |i: usize, j: usize| {
            let c = draws.iter().map(|d| (d[i] - mean[i]) * (d[j] - mean[j])).sum::<f64>() / (m - 1.0);
            // Stan's pull towards a small diagonal, for a short window.
            m / (m + 5.0) * c + if i == j { 1e-3 * 5.0 / (m + 5.0) } else { 0.0 }
        };
        if n <= DENSE {
            let mut full = vec![0.0; n * n];
            for i in 0..n {
                for j in 0..=i {
                    full[i * n + j] = cov(i, j);
                    full[j * n + i] = full[i * n + j];
                }
            }
            if let Some(factor) = cholesky(&full, n) {
                return Metric { n, cov: full, factor: Some(factor) };
            }
        }
        Metric { n, cov: (0..n).map(|i| cov(i, i)).collect(), factor: None }
    }

    fn velocity(&self, p: &[f64], v: &mut [f64]) {
        let n = self.n;
        if self.factor.is_none() {
            (0..n).for_each(|i| v[i] = self.cov[i] * p[i]);
            return;
        }
        for i in 0..n {
            v[i] = self.cov[i * n..(i + 1) * n].iter().zip(p).map(|(a, b)| a * b).sum();
        }
    }

    /// A momentum whose covariance is the inverse of `cov`.
    fn momentum(&self, random: &mut Random) -> Vec<f64> {
        let n = self.n;
        let mut z: Vec<f64> = (0..n).map(|_| random.normal()).collect();
        match &self.factor {
            None => (0..n).for_each(|i| z[i] /= self.cov[i].sqrt()),
            Some(l) => {
                for i in (0..n).rev() {
                    let after: f64 = (i + 1..n).map(|j| l[j * n + i] * z[j]).sum();
                    z[i] = (z[i] - after) / l[i * n + i];
                }
            }
        }
        z
    }
}

fn cholesky(a: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let s: f64 = (0..j).map(|k| l[i * n + k] * l[j * n + k]).sum();
            let v = a[i * n + j] - s;
            l[i * n + j] = if i == j {
                if !(v > 0.0) {
                    return None;
                }
                v.sqrt()
            } else {
                v / l[j * n + j]
            };
        }
    }
    Some(l)
}

#[derive(Clone)]
struct State {
    q: Vec<f64>,
    p: Vec<f64>,
    /// The velocity that `p` gives.
    v: Vec<f64>,
    g: Vec<f64>,
    log: f64,
}

/// Part of a path, built out from one end.
struct Tree {
    first: State,
    last: State,
    /// The momenta added up.
    rho: Vec<f64>,
    pick: Vec<f64>,
    pick_g: Vec<f64>,
    pick_log: f64,
    pick_energy: f64,
    weight: f64,
    good: bool,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn add(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

fn log_add(a: f64, b: f64) -> f64 {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    if high == f64::NEG_INFINITY { high } else { high + (low - high).exp().ln_1p() }
}

/// Whether both ends still move apart along the summed momentum.
fn onwards(rho: &[f64], a: &State, b: &State) -> bool {
    dot(&a.v, rho) > 0.0 && dot(&b.v, rho) > 0.0
}

struct Walk<'a> {
    target: &'a mut dyn Target,
    metric: Metric,
    random: Random,
    step: f64,
    start: f64,
    accept: f64,
    steps: f64,
    diverged: bool,
}

impl Walk<'_> {
    fn energy(&self, s: &State) -> f64 {
        0.5 * dot(&s.p, &s.v) - s.log
    }

    fn leap(&mut self, s: &State, step: f64) -> Result<State, Halt> {
        let n = s.q.len();
        let mut p: Vec<f64> = (0..n).map(|i| s.p[i] + 0.5 * step * s.g[i]).collect();
        let mut v = vec![0.0; n];
        self.metric.velocity(&p, &mut v);
        let q: Vec<f64> = (0..n).map(|i| s.q[i] + step * v[i]).collect();
        let mut g = vec![0.0; n];
        let log = self.target.density(&q, &mut g)?.unwrap_or(f64::NEG_INFINITY);
        if log > f64::NEG_INFINITY {
            (0..n).for_each(|i| p[i] += 0.5 * step * g[i]);
            self.metric.velocity(&p, &mut v);
        }
        Ok(State { q, p, v, g, log })
    }

    fn build(&mut self, from: &State, depth: usize, way: f64) -> Result<Tree, Halt> {
        if depth == 0 {
            let s = self.leap(from, way * self.step)?;
            let h = self.energy(&s);
            let off = if h.is_nan() { f64::INFINITY } else { h - self.start };
            self.accept += (-off).exp().min(1.0);
            self.steps += 1.0;
            let good = off <= LOST;
            self.diverged |= !good;
            return Ok(Tree {
                rho: s.p.clone(),
                pick: s.q.clone(),
                pick_g: s.g.clone(),
                pick_log: s.log,
                pick_energy: h,
                weight: -off,
                good,
                first: s.clone(),
                last: s,
            });
        }
        let a = self.build(from, depth - 1, way)?;
        if !a.good {
            return Ok(a);
        }
        let b = self.build(&a.last, depth - 1, way)?;
        if !b.good {
            return Ok(Tree { good: false, ..a });
        }
        let weight = log_add(a.weight, b.weight);
        let second = self.random.uniform().ln() < b.weight - weight;
        Ok(self.join(a, b, weight, second))
    }

    fn join(&self, a: Tree, b: Tree, weight: f64, second: bool) -> Tree {
        let rho = add(&a.rho, &b.rho);
        let good = onwards(&rho, &a.first, &b.last)
            && onwards(&add(&a.rho, &b.first.p), &a.first, &b.first)
            && onwards(&add(&b.rho, &a.last.p), &a.last, &b.last);
        let (pick, pick_g, pick_log, pick_energy) = if second {
            (b.pick, b.pick_g, b.pick_log, b.pick_energy)
        } else {
            (a.pick, a.pick_g, a.pick_log, a.pick_energy)
        };
        Tree { first: a.first, last: b.last, rho, pick, pick_g, pick_log, pick_energy, weight, good }
    }

    /// One draw. The state comes back with its slopes, the energy, and whether
    /// the path was as long as it may be.
    #[allow(clippy::type_complexity)]
    fn draw(&mut self, q: &[f64], g: &[f64], log: f64) -> Result<(Vec<f64>, Vec<f64>, f64, f64, bool), Halt> {
        let p = self.metric.momentum(&mut self.random);
        let mut v = vec![0.0; q.len()];
        self.metric.velocity(&p, &mut v);
        let s = State { q: q.to_vec(), p, v, g: g.to_vec(), log };
        self.start = self.energy(&s);
        (self.accept, self.steps, self.diverged) = (0.0, 0.0, false);
        let mut out = (s.q.clone(), s.g.clone(), log, self.start);
        // The whole path, from its backward end to its forward one.
        let (mut back, mut front, mut rho, mut weight) = (s.clone(), s.clone(), s.p.clone(), 0.0);
        for depth in 0..DEEPEST {
            let forward = self.random.uniform() < 0.5;
            let way = if forward { 1.0 } else { -1.0 };
            let new = self.build(if forward { &front } else { &back }, depth, way)?;
            if !new.good {
                return Ok((out.0, out.1, out.2, out.3, false));
            }
            // The new half is favoured, which moves the draw further.
            if self.random.uniform().ln() < new.weight - weight {
                out = (new.pick, new.pick_g, new.pick_log, new.pick_energy);
            }
            weight = log_add(weight, new.weight);
            // `near` is where the new half joins the old one.
            let (near, far) = (new.first, new.last);
            let (old_near, old_far) = if forward { (&front, &back) } else { (&back, &front) };
            let whole = add(&rho, &new.rho);
            let on = onwards(&whole, old_far, &far)
                && onwards(&add(&rho, &near.p), old_far, &near)
                && onwards(&add(&new.rho, &old_near.p), old_near, &far);
            rho = whole;
            if forward { front = far } else { back = far }
            if !on {
                return Ok((out.0, out.1, out.2, out.3, false));
            }
        }
        Ok((out.0, out.1, out.2, out.3, true))
    }

    /// Doubles or halves the step until one of them is about as likely to be
    /// taken as not.
    fn rough_step(&mut self, q: &[f64], g: &[f64], log: f64) -> Result<(), Halt> {
        let mut way = 0.0;
        for _ in 0..100 {
            let p = self.metric.momentum(&mut self.random);
            let mut v = vec![0.0; q.len()];
            self.metric.velocity(&p, &mut v);
            let s = State { q: q.to_vec(), p, v, g: g.to_vec(), log };
            let start = self.energy(&s);
            let end = self.leap(&s, self.step)?;
            let gain = start - self.energy(&end);
            let up = if gain.is_finite() && gain > 0.8_f64.ln() { 1.0 } else { -1.0 };
            if way == 0.0 {
                way = up;
            }
            if up != way {
                break;
            }
            self.step *= 2f64.powf(way);
            if !(1e-12..1e6).contains(&self.step) {
                break;
            }
        }
        Ok(())
    }
}

/// Nesterov's dual averaging, with Stan's constants.
struct Pace {
    centre: f64,
    count: f64,
    miss: f64,
    smooth: f64,
}

impl Pace {
    fn new(step: f64) -> Pace {
        Pace { centre: (10.0 * step).ln(), count: 0.0, miss: 0.0, smooth: 0.0 }
    }

    fn learn(&mut self, accepted: f64, target: f64) -> f64 {
        self.count += 1.0;
        let share = 1.0 / (self.count + 10.0);
        self.miss = (1.0 - share) * self.miss + share * (target - accepted);
        let log = self.centre - self.miss * self.count.sqrt() / 0.05;
        let keep = self.count.powf(-0.75);
        self.smooth = keep * log + (1.0 - keep) * self.smooth;
        log.exp()
    }
}

/// Where the metric is learnt anew, as draws of the warm-up counted from its
/// start. Stan's windows, which double in length.
fn windows(warmup: usize) -> (usize, Vec<usize>) {
    if warmup < 20 {
        return (warmup, vec![]);
    }
    let (first, last, base) =
        if warmup < 150 { (warmup * 15 / 100, warmup / 10, warmup) } else { (75, 50, 25) };
    let end = warmup - last;
    let mut ends = vec![];
    let (mut at, mut size) = (first, base);
    while at < end {
        // A window that would leave too little for the next takes the rest.
        let next = if at + 3 * size > end { end } else { at + size };
        ends.push(next);
        at = next;
        size *= 2;
    }
    (first, ends)
}

pub fn chain(target: &mut dyn Target, n: usize, o: Options, seed: u64) -> Result<Chain, Halt> {
    let mut random = Random::new(seed);
    let mut g = vec![0.0; n];
    let mut found = None;
    for k in 0..200 {
        // Nearer to the middle of the prior each time.
        let wide = 1.0 / (1.0 + f64::from(k) / 20.0);
        let q: Vec<f64> = (0..n).map(|_| wide * (2.0 * random.uniform() - 1.0)).collect();
        if let Some(log) = target.density(&q, &mut g)? {
            if log.is_finite() && g.iter().all(|g| g.is_finite()) {
                found = Some((q, log));
                break;
            }
        }
    }
    let Some((mut q, mut log)) = found else { return Err(Halt::NoStart) };
    let mut w = Walk {
        target,
        metric: Metric::unit(n),
        random,
        step: 0.5,
        start: 0.0,
        accept: 0.0,
        steps: 0.0,
        diverged: false,
    };
    w.rough_step(&q, &g, log)?;
    let mut pace = Pace::new(w.step);
    let (first, ends) = windows(o.warmup);
    let mut window: Vec<Vec<f64>> = Vec::new();
    let mut out = Chain { draws: Vec::with_capacity(o.draws), divergences: 0, longest: 0, energies: vec![] };
    for i in 0..o.warmup + o.draws {
        let energy;
        let long;
        (q, g, log, energy, long) = w.draw(&q, &g, log)?;
        if i < o.warmup {
            w.step = pace.learn(w.accept / w.steps, o.target);
            if i >= first && ends.last().is_some_and(|e| i < *e) {
                window.push(q.clone());
            }
            if ends.contains(&(i + 1)) && window.len() > 1 {
                w.metric = Metric::learn(&window);
                window.clear();
                w.rough_step(&q, &g, log)?;
                pace = Pace::new(w.step);
            }
            if i + 1 == o.warmup {
                w.step = pace.smooth.exp();
            }
            continue;
        }
        out.divergences += usize::from(w.diverged);
        out.longest += usize::from(long);
        out.energies.push(energy);
        out.draws.push(q.clone());
    }
    Ok(out)
}
