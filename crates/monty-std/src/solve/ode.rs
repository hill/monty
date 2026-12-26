//! Ordinary differential equations. Dormand and Prince's method takes the
//! ordinary ones and Radau IIA the stiff ones, both of order five and both
//! as in Hairer, Norsett and Wanner, "Solving Ordinary Differential
//! Equations" I and II.
//!
//! Only the values choose the steps. The slopes that travel with them are
//! then those of the numbers that come out, which a fit depends on.

use super::lu::{Complex, Lu};
use crate::kernel::{Fault, Real};
use crate::stats::fail;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Method {
    /// Explicit until the equations turn stiff.
    Auto,
    Explicit,
    Stiff,
}

#[derive(Clone, Copy)]
pub struct Options {
    pub method: Method,
    pub rtol: f64,
    pub atol: f64,
    pub most: usize,
}

/// The right-hand side.
pub trait Slope<T> {
    fn at(&mut self, t: f64, y: &[T], out: &mut [T]) -> Result<(), Fault>;
    /// The slope of each rate along each part of the state, row by row.
    fn jacobian(&mut self, t: f64, y: &[f64], out: &mut [f64]) -> Result<(), Fault>;
    /// Told of each step as it is taken, it says whether to go on.
    fn seen(&mut self, _step: &Piece<T>) -> Result<bool, Fault> {
        Ok(true)
    }
}

/// A step, and the polynomial that fills it in.
pub struct Piece<T> {
    pub from: f64,
    pub width: f64,
    start: Vec<T>,
    /// Groups of one number for each part of the state.
    shape: Shape<T>,
}

enum Shape<T> {
    Explicit([Vec<T>; 4]),
    Stiff([Vec<T>; 3]),
}

impl<T: Real> Piece<T> {
    pub fn at(&self, t: f64) -> Vec<T> {
        let x = (t - self.from) / self.width;
        let y = &self.start;
        match &self.shape {
            // The nested form of Hairer's `contd5`.
            Shape::Explicit([a, b, c, d]) => {
                let rest = 1.0 - x;
                (0..y.len()).map(|i| y[i] + (a[i] + (b[i] + (c[i] + d[i] * rest) * x) * rest) * x).collect()
            }
            Shape::Stiff([a, b, c]) => {
                (0..y.len()).map(|i| y[i] + (a[i] + (b[i] + c[i] * x) * x) * x).collect()
            }
        }
    }
}

pub struct Run<T> {
    pub pieces: Vec<Piece<T>>,
    pub steps: usize,
    pub rejected: usize,
    pub method: Method,
    pub stopped: bool,
}

const C: [f64; 6] = [0.0, 0.2, 0.3, 0.8, 8.0 / 9.0, 1.0];
const A: [&[f64]; 6] = [
    &[],
    &[0.2],
    &[3.0 / 40.0, 9.0 / 40.0],
    &[44.0 / 45.0, -56.0 / 15.0, 32.0 / 9.0],
    &[19372.0 / 6561.0, -25360.0 / 2187.0, 64448.0 / 6561.0, -212.0 / 729.0],
    &[9017.0 / 3168.0, -355.0 / 33.0, 46732.0 / 5247.0, 49.0 / 176.0, -5103.0 / 18656.0],
];
const B: [f64; 6] = [35.0 / 384.0, 0.0, 500.0 / 1113.0, 125.0 / 192.0, -2187.0 / 6784.0, 11.0 / 84.0];
const E: [f64; 7] =
    [71.0 / 57600.0, 0.0, -71.0 / 16695.0, 71.0 / 1920.0, -17253.0 / 339200.0, 22.0 / 525.0, -1.0 / 40.0];
const D: [f64; 7] = [
    -12715105075.0 / 11282082432.0,
    0.0,
    87487479700.0 / 32700410799.0,
    -10690763975.0 / 1880347072.0,
    701980252875.0 / 199316789632.0,
    -1453857185.0 / 822651844.0,
    69997945.0 / 29380423.0,
];

struct Walk<'a, T> {
    f: &'a mut dyn Slope<T>,
    o: Options,
    end: f64,
    t: f64,
    y: Vec<T>,
    dy: Vec<T>,
    h: f64,
    run: Run<T>,
}

/// Follows the equations from `from` to `to`, which may be the earlier.
pub fn integrate<T: Real>(
    f: &mut dyn Slope<T>,
    (from, to): (f64, f64),
    y: &[T],
    o: Options,
) -> Result<Run<T>, Fault> {
    let mut dy = vec![T::of(0.0); y.len()];
    f.at(from, y, &mut dy)?;
    let method = if o.method == Method::Stiff { Method::Stiff } else { Method::Explicit };
    let run = Run { pieces: vec![], steps: 0, rejected: 0, method, stopped: false };
    let mut w = Walk { f, o, end: to, t: from, y: y.to_vec(), dy, h: 0.0, run };
    if y.is_empty() || from == to {
        return Ok(w.run);
    }
    w.h = w.first_step(if method == Method::Stiff { 3.0 } else { 5.0 })?;
    if method == Method::Stiff || w.explicit()? {
        w.run.method = Method::Stiff;
        w.stiff()?;
    }
    Ok(w.run)
}

fn norm(n: usize, part: impl Fn(usize) -> f64) -> f64 {
    ((0..n).map(|i| part(i).powi(2)).sum::<f64>() / n as f64).sqrt()
}

fn all_finite<T: Real>(y: &[T]) -> bool {
    y.iter().all(|x| x.get().is_finite())
}

impl<T: Real> Walk<'_, T> {
    fn scale(&self, i: usize, next: f64) -> f64 {
        self.o.atol + self.o.rtol * self.y[i].get().abs().max(next.abs())
    }

    /// Hairer I, section II.4.
    fn first_step(&mut self, order: f64) -> Result<f64, Fault> {
        let n = self.y.len();
        let span = self.end - self.t;
        let (y, dy) = (&self.y, &self.dy);
        let d0 = norm(n, |i| y[i].get() / self.scale(i, 0.0));
        let d1 = norm(n, |i| dy[i].get() / self.scale(i, 0.0));
        let h0 = if d0 < 1e-5 || d1 < 1e-5 { 1e-6 * span.abs().min(1.0) } else { 0.01 * d0 / d1 };
        let h0 = h0.min(span.abs()) * span.signum();
        let next: Vec<T> = (0..n).map(|i| y[i] + dy[i] * h0).collect();
        let mut then = vec![T::of(0.0); n];
        if !all_finite(&next) {
            return Ok(h0 * 1e-3);
        }
        self.f.at(self.t + h0, &next, &mut then)?;
        let d2 = norm(n, |i| (then[i].get() - self.dy[i].get()) / self.scale(i, 0.0)) / h0.abs();
        let most = d1.max(d2);
        let h1 = if most <= 1e-15 { (h0.abs() * 1e-3).max(1e-6) } else { (0.01 / most).powf(1.0 / order) };
        let h = h1.min(100.0 * h0.abs()).min(span.abs());
        Ok(if h.is_finite() && h > 0.0 { h * span.signum() } else { h0 })
    }

    /// What is left to do, or an error when there is no getting there.
    fn check(&mut self) -> Result<bool, Fault> {
        let left = self.end - self.t;
        if left == 0.0 || self.run.stopped {
            return Ok(false);
        }
        if self.run.steps + self.run.rejected >= self.o.most {
            let hint = match self.run.method {
                Method::Stiff => "raise the most steps, or loosen rtol and atol",
                _ => "try method: \"stiff\", or loosen rtol and atol",
            };
            let message = format!("the solution needs more than {} steps, and is only at {}", self.o.most, self.t);
            return Err(Fault::Error(monty_vm::Error::new(message, 0).hint(hint)));
        }
        if self.h.abs() < 16.0 * f64::EPSILON * self.t.abs().max(left.abs() * 1e-3) {
            return Ok(fail(format!(
                "the solution breaks down near {}, where no step is small enough. It may run off to infinity there",
                self.t
            ))?);
        }
        // Stretch the last step a little rather than leave a sliver.
        if (self.h * 1.01).abs() >= left.abs() {
            self.h = left;
        }
        Ok(true)
    }

    fn take(&mut self, h: f64, y: Vec<T>, dy: Vec<T>, shape: Shape<T>) -> Result<(), Fault> {
        let start = std::mem::replace(&mut self.y, y);
        self.dy = dy;
        let piece = Piece { from: self.t, width: h, start, shape };
        self.t = if h == self.end - self.t { self.end } else { self.t + h };
        self.run.steps += 1;
        self.run.stopped = !self.f.seen(&piece)?;
        self.run.pieces.push(piece);
        Ok(())
    }

    /// True when the equations turned stiff on the way.
    fn explicit(&mut self) -> Result<bool, Fault> {
        let n = self.y.len();
        let zero = vec![T::of(0.0); n];
        let mut k: Vec<Vec<T>> = vec![zero.clone(); 7];
        let (mut stage, mut next) = (zero.clone(), zero);
        let (mut before, mut refused) = (1e-4_f64, false);
        let (mut stiff, mut calm) = (0, 0);
        while self.check()? {
            let h = self.h;
            k[0].copy_from_slice(&self.dy);
            let mut good = true;
            for s in 1..6 {
                for i in 0..n {
                    stage[i] = A[s].iter().enumerate().fold(self.y[i], |acc, (j, a)| acc + k[j][i] * (a * h));
                }
                good = all_finite(&stage);
                if !good {
                    break;
                }
                let (_, rest) = k.split_at_mut(s);
                self.f.at(self.t + C[s] * h, &stage, &mut rest[0])?;
            }
            if good {
                for i in 0..n {
                    next[i] = (0..6).filter(|j| *j != 1).fold(self.y[i], |acc, j| acc + k[j][i] * (B[j] * h));
                }
                good = all_finite(&next);
            }
            if good {
                self.f.at(self.t + h, &next, &mut k[6])?;
                good = all_finite(&k[6]);
            }
            let error = if good {
                norm(n, |i| h * (0..7).map(|j| E[j] * k[j][i].get()).sum::<f64>() / self.scale(i, next[i].get()))
            } else {
                f64::INFINITY
            };
            if !(error <= 1.0) {
                self.run.rejected += 1;
                refused = true;
                self.h = h * if error.is_finite() { (0.9 * error.powf(-0.17)).clamp(0.2, 1.0) } else { 0.1 };
                continue;
            }
            // How far the last two stages are apart measures the fastest rate.
            let top: f64 = (0..n).map(|i| (k[6][i].get() - k[5][i].get()).powi(2)).sum();
            let foot: f64 = (0..n).map(|i| (next[i].get() - stage[i].get()).powi(2)).sum();
            if foot > 0.0 && h.abs() * (top / foot).sqrt() > 3.25 {
                calm = 0;
                stiff += 1;
            } else if stiff > 0 {
                calm += 1;
                if calm == 6 {
                    (stiff, calm) = (0, 0);
                }
            }
            let gap: Vec<T> = (0..n).map(|i| next[i] - self.y[i]).collect();
            let bend: Vec<T> = (0..n).map(|i| k[0][i] * h - gap[i]).collect();
            let twist = (0..n).map(|i| gap[i] - k[6][i] * h - bend[i]).collect();
            let last = (0..n).map(|i| (0..7).fold(T::of(0.0), |acc, j| acc + k[j][i] * (D[j] * h))).collect();
            self.take(h, next.clone(), k[6].clone(), Shape::Explicit([gap, bend, twist, last]))?;
            let grow = 0.9 * error.max(1e-10).powf(-0.17) * before.powf(0.04);
            self.h = h * grow.clamp(0.2, if refused { 1.0 } else { 10.0 });
            before = error.max(1e-4);
            refused = false;
            if stiff >= 15 && self.o.method == Method::Auto {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn stiff(&mut self) -> Result<(), Fault> {
        let n = self.y.len();
        let six = 6f64.sqrt();
        let c = [(4.0 - six) / 10.0, (4.0 + six) / 10.0, 1.0];
        let e = [(-13.0 - 7.0 * six) / 3.0, (-13.0 + 7.0 * six) / 3.0, -1.0 / 3.0];
        let real = 3.0 + 3f64.powf(2.0 / 3.0) - 3f64.cbrt();
        let pair = Complex(
            3.0 + 0.5 * (3f64.cbrt() - 3f64.powf(2.0 / 3.0)),
            -0.5 * (3f64.powf(5.0 / 6.0) + 3f64.powf(7.0 / 6.0)),
        );
        let p = [
            [13.0 / 3.0 + 7.0 * six / 3.0, -23.0 / 3.0 - 22.0 * six / 3.0, 10.0 / 3.0 + 5.0 * six],
            [13.0 / 3.0 - 7.0 * six / 3.0, -23.0 / 3.0 + 22.0 * six / 3.0, 10.0 / 3.0 - 5.0 * six],
            [1.0 / 3.0, -8.0 / 3.0, 10.0 / 3.0],
        ];
        let tol = (10.0 * f64::EPSILON / self.o.rtol).max(self.o.rtol.sqrt().min(0.03));
        let mut jac = vec![0.0; n * n];
        let mut factors: Option<(Lu<f64>, Lu<Complex>)> = None;
        let mut factored_at = 0.0;
        let (mut fresh, mut have) = (false, false);
        let mut old: Option<(f64, f64)> = None;
        let mut last: Option<Piece<T>> = None;
        while self.check()? {
            let mut refused = false;
            // A step is tried until it holds.
            loop {
                let h = self.h;
                if !have {
                    let y: Vec<f64> = self.y.iter().map(|y| y.get()).collect();
                    self.f.jacobian(self.t, &y, &mut jac)?;
                    (have, fresh) = (true, true);
                    factors = None;
                }
                if factors.is_none() || factored_at != h {
                    factored_at = h;
                    let one = |i: usize, j: usize, k: f64| if i == j { k - jac[i * n + j] } else { -jac[i * n + j] };
                    let a = Lu::new(n, |i, j| one(i, j, real / h));
                    let b = Lu::new(n, |i, j| {
                        Complex(one(i, j, pair.0 / h), if i == j { pair.1 / h } else { 0.0 })
                    });
                    factors = a.zip(b);
                }
                let solved = match &factors {
                    Some(f) => {
                        let guess: [Vec<T>; 3] = match &last {
                            // Where the last polynomial would go on to.
                            Some(piece) => c.map(|c| {
                                let y = piece.at(self.t + c * h);
                                (0..n).map(|i| y[i] - self.y[i]).collect()
                            }),
                            None => [vec![T::of(0.0); n], vec![T::of(0.0); n], vec![T::of(0.0); n]],
                        };
                        self.newton(h, c, (real, pair), f, guess, tol)?
                    }
                    None => None,
                };
                let Some((z, rounds, rate)) = solved else {
                    self.run.rejected += 1;
                    if fresh || factors.is_none() {
                        self.h = 0.5 * h;
                    } else {
                        have = false;
                    }
                    factors = None;
                    if !self.check()? {
                        return Ok(());
                    }
                    continue;
                };
                let Some((lu, _)) = &factors else { continue };
                let next: Vec<T> = (0..n).map(|i| self.y[i] + z[2][i]).collect();
                let ze: Vec<f64> = (0..n).map(|i| (0..3).map(|s| e[s] * z[s][i].get()).sum::<f64>() / h).collect();
                let mut error: Vec<f64> = (0..n).map(|i| self.dy[i].get() + ze[i]).collect();
                lu.solve(&mut error);
                let mut size = norm(n, |i| error[i] / self.scale(i, next[i].get()));
                if size > 1.0 && (refused || self.run.steps == 0) {
                    let moved: Vec<T> = (0..n).map(|i| self.y[i] + T::of(error[i])).collect();
                    let mut there = vec![T::of(0.0); n];
                    self.f.at(self.t, &moved, &mut there)?;
                    error = (0..n).map(|i| there[i].get() + ze[i]).collect();
                    lu.solve(&mut error);
                    size = norm(n, |i| error[i] / self.scale(i, next[i].get()));
                }
                let safety = 0.9 * 13.0 / (12.0 + rounds as f64);
                let trend = match old {
                    Some((was_h, was)) if size > 0.0 => (h / was_h).abs() * (was / size).powf(0.25),
                    _ => 1.0,
                };
                let grow = safety * trend.min(1.0) * size.max(1e-12).powf(-0.25);
                if !(size <= 1.0) {
                    self.run.rejected += 1;
                    refused = true;
                    self.h = h * if size.is_finite() { grow.max(0.2) } else { 0.1 };
                    factors = None;
                    if !self.check()? {
                        return Ok(());
                    }
                    continue;
                }
                let mut then = vec![T::of(0.0); n];
                self.f.at(self.t + h, &next, &mut then)?;
                let shape = [0, 1, 2]
                    .map(|k| (0..n).map(|i| z[0][i] * p[0][k] + z[1][i] * p[1][k] + z[2][i] * p[2][k]).collect());
                old = Some((h, size.max(1e-12)));
                let make = |shape| Piece { from: 0.0, width: h, start: vec![], shape };
                let shape: [Vec<T>; 3] = shape;
                let copy = Piece { from: self.t, start: self.y.clone(), ..make(Shape::Stiff(shape.clone())) };
                self.take(h, next, then, Shape::Stiff(shape))?;
                last = Some(copy);
                fresh = false;
                let slow = rounds > 2 && rate > 1e-3;
                let grow = grow.min(10.0);
                if slow {
                    have = false;
                }
                if slow || grow >= 1.2 {
                    factors = None;
                    self.h = h * if slow { grow } else { grow.max(1.0) };
                } else if grow < 1.0 && size > 0.5 {
                    factors = None;
                    self.h = h * grow;
                } else {
                    self.h = h;
                }
                break;
            }
        }
        Ok(())
    }

    /// Solves for the three stages. None when it does not settle.
    #[allow(clippy::type_complexity)]
    fn newton(
        &mut self,
        h: f64,
        c: [f64; 3],
        (real, pair): (f64, Complex),
        (lu, lu2): &(Lu<f64>, Lu<Complex>),
        guess: [Vec<T>; 3],
        tol: f64,
    ) -> Result<Option<([Vec<T>; 3], usize, f64)>, Fault> {
        const T_: [[f64; 3]; 3] = [
            [0.09443876248897524, -0.14125529502095421, 0.03002919410514742],
            [0.25021312296533332, 0.20412935229379994, -0.38294211275726192],
            [1.0, 1.0, 0.0],
        ];
        const TI: [[f64; 3]; 3] = [
            [4.17871859155190428, 0.32768282076106237, 0.52337644549944951],
            [-4.17871859155190428, -0.32768282076106237, 0.47662355450055044],
            [0.50287263494578682, -2.57192694985560522, 0.59603920482822492],
        ];
        const ROUNDS: usize = 6;
        /// The slopes settle at the same pace as the values, from further off.
        const SLOPE_ROUNDS: usize = 40;
        let n = self.y.len();
        let mix = |m: &[[f64; 3]; 3], v: &[Vec<T>; 3]| -> [Vec<T>; 3] {
            [0, 1, 2].map(|r| (0..n).map(|i| v[0][i] * m[r][0] + v[1][i] * m[r][1] + v[2][i] * m[r][2]).collect())
        };
        let mut w = mix(&TI, &guess);
        let mut z = guess;
        let mut f = [vec![T::of(0.0); n], vec![T::of(0.0); n], vec![T::of(0.0); n]];
        let (mut was, mut rate) = (None::<f64>, 0.0);
        let mut settled = None;
        let (a, b) = (real / h, Complex(pair.0 / h, pair.1 / h));
        for round in 0..ROUNDS + SLOPE_ROUNDS {
            for s in 0..3 {
                let at: Vec<T> = (0..n).map(|i| self.y[i] + z[s][i]).collect();
                if !all_finite(&at) {
                    return Ok(None);
                }
                self.f.at(self.t + c[s] * h, &at, &mut f[s])?;
                if !all_finite(&f[s]) {
                    return Ok(None);
                }
            }
            let g = mix(&TI, &f);
            let mut r1: Vec<T> = (0..n).map(|i| g[0][i] - w[0][i] * a).collect();
            let mut r2: Vec<T> = (0..n).map(|i| g[1][i] - (w[1][i] * b.0 - w[2][i] * b.1)).collect();
            let mut r3: Vec<T> = (0..n).map(|i| g[2][i] - (w[2][i] * b.0 + w[1][i] * b.1)).collect();
            let mut one = vec![0.0; n];
            let mut two = vec![Complex(0.0, 0.0); n];
            for k in 0..=T::SLOPES {
                let part = |x: &T| if k == 0 { x.get() } else { x.slope(k - 1) };
                for i in 0..n {
                    one[i] = part(&r1[i]);
                    two[i] = Complex(part(&r2[i]), part(&r3[i]));
                }
                lu.solve(&mut one);
                lu2.solve(&mut two);
                for i in 0..n {
                    if k == 0 {
                        (r1[i], r2[i], r3[i]) = (T::of(one[i]), T::of(two[i].0), T::of(two[i].1));
                        // The slopes are needed below, so they are put back.
                        for j in 0..T::SLOPES {
                            r1[i].set_slope(j, g[0][i].slope(j) - w[0][i].slope(j) * a);
                            r2[i].set_slope(j, g[1][i].slope(j) - (w[1][i].slope(j) * b.0 - w[2][i].slope(j) * b.1));
                            r3[i].set_slope(j, g[2][i].slope(j) - (w[2][i].slope(j) * b.0 + w[1][i].slope(j) * b.1));
                        }
                    } else {
                        r1[i].set_slope(k - 1, one[i]);
                        r2[i].set_slope(k - 1, two[i].0);
                        r3[i].set_slope(k - 1, two[i].1);
                    }
                }
            }
            let steps = [r1, r2, r3];
            let size = (norm(n, |i| steps[0][i].get() / self.scale(i, 0.0)).powi(2)
                + norm(n, |i| steps[1][i].get() / self.scale(i, 0.0)).powi(2)
                + norm(n, |i| steps[2][i].get() / self.scale(i, 0.0)).powi(2))
                / 3.0;
            let size = size.sqrt();
            if settled.is_none() {
                if let Some(was) = was {
                    rate = size / was;
                    let left = (ROUNDS - round.min(ROUNDS)) as i32;
                    if rate >= 1.0 || rate.powi(left) / (1.0 - rate) * size > tol || round >= ROUNDS {
                        return Ok(None);
                    }
                }
                if !size.is_finite() {
                    return Ok(None);
                }
            }
            for s in 0..3 {
                for i in 0..n {
                    w[s][i] = w[s][i] + steps[s][i];
                }
            }
            z = mix(&T_, &w);
            if settled.is_none() && (size == 0.0 || (was.is_some() && rate / (1.0 - rate) * size < tol)) {
                settled = Some(round + 1);
            }
            was = Some(size);
            if let Some(rounds) = settled {
                let still = (0..T::SLOPES).all(|k| {
                    (0..n).all(|i| {
                        let most = (0..3).map(|s| w[s][i].slope(k).abs()).fold(0.0, f64::max);
                        (0..3).all(|s| steps[s][i].slope(k).abs() <= 1e-9 * most + 1e-14)
                    })
                });
                if still || round + 1 >= ROUNDS + SLOPE_ROUNDS {
                    return Ok(Some((z, rounds, rate)));
                }
            }
        }
        Ok(None)
    }
}
