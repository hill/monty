//! Roots, least values and areas.

use super::lu::Lu;
use crate::kernel::{Fault, Real};
use crate::stats::fail;
use monty_vm::Error;

type Cost<'a> = &'a mut dyn FnMut(f64) -> Result<f64, Fault>;

/// Brent's method, from "Algorithms for Minimization without Derivatives".
pub fn root(f: Cost, low: f64, high: f64) -> Result<f64, Fault> {
    let (mut a, mut b) = (low, high);
    let (mut fa, mut fb) = (f(a)?, f(b)?);
    if fa == 0.0 {
        return Ok(a);
    }
    if fb == 0.0 {
        return Ok(b);
    }
    if !(fa * fb < 0.0) {
        let message = format!("the function is {fa} at {a} and {fb} at {b}, so a root between them is not certain");
        return Err(Error::new(message, 0).hint("give two ends where the function has opposite signs").into());
    }
    let (mut c, mut fc) = (a, fa);
    let mut d = b - a;
    let mut e = d;
    for _ in 0..500 {
        if fb * fc > 0.0 {
            (c, fc) = (a, fa);
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            (a, b, c) = (b, c, b);
            (fa, fb, fc) = (fb, fc, fb);
        }
        let tol = 2.0 * f64::EPSILON * b.abs() + f64::MIN_POSITIVE;
        let m = 0.5 * (c - b);
        if m.abs() <= tol || fb == 0.0 {
            return Ok(b);
        }
        if e.abs() >= tol && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q) = if a == c {
                (2.0 * m * s, 1.0 - s)
            } else {
                let (q, r) = (fa / fc, fb / fc);
                (s * (2.0 * m * q * (q - r) - (b - a) * (r - 1.0)), (q - 1.0) * (r - 1.0) * (s - 1.0))
            };
            if p > 0.0 {
                q = -q;
            } else {
                p = -p;
            }
            if 2.0 * p < (3.0 * m * q - (tol * q).abs()).min((e * q).abs()) {
                e = d;
                d = p / q;
            } else {
                d = m;
                e = m;
            }
        } else {
            d = m;
            e = m;
        }
        (a, fa) = (b, fb);
        b += if d.abs() > tol { d } else { tol.copysign(m) };
        fb = f(b)?;
    }
    Ok(b)
}

/// The least value between two ends, by golden section and parabolas.
pub fn lowest(f: Cost, low: f64, high: f64) -> Result<(f64, f64), Fault> {
    let golden = 0.5 * (3.0 - 5f64.sqrt());
    let (mut a, mut b) = (low, high);
    let mut x = a + golden * (b - a);
    let (mut w, mut v) = (x, x);
    let mut fx = f(x)?;
    let (mut fw, mut fv) = (fx, fx);
    let (mut d, mut e) = (0.0_f64, 0.0_f64);
    for _ in 0..500 {
        let m = 0.5 * (a + b);
        let tol = 1e-9 * x.abs() + 1e-12 * (high - low);
        if (x - m).abs() <= 2.0 * tol - 0.5 * (b - a) {
            break;
        }
        let mut fold = true;
        if e.abs() > tol {
            let r = (x - w) * (fx - fv);
            let mut q = (x - v) * (fx - fw);
            let mut p = (x - v) * q - (x - w) * r;
            q = 2.0 * (q - r);
            if q > 0.0 {
                p = -p;
            }
            q = q.abs();
            let was = e;
            e = d;
            if p.abs() < (0.5 * q * was).abs() && p > q * (a - x) && p < q * (b - x) {
                d = p / q;
                let u = x + d;
                if u - a < 2.0 * tol || b - u < 2.0 * tol {
                    d = tol.copysign(m - x);
                }
                fold = false;
            }
        }
        if fold {
            e = if x < m { b - x } else { a - x };
            d = golden * e;
        }
        let u = x + if d.abs() >= tol { d } else { tol.copysign(d) };
        let fu = f(u)?;
        if fu <= fx {
            if u < x { b = x } else { a = x }
            (v, w, x) = (w, x, u);
            (fv, fw, fx) = (fw, fx, fu);
        } else {
            if u < x { a = u } else { b = u }
            if fu <= fw || w == x {
                (v, w) = (w, u);
                (fv, fw) = (fw, fu);
            } else if fu <= fv || v == x || v == w {
                (v, fv) = (u, fu);
            }
        }
    }
    // The ends themselves are never tried above.
    for end in [low, high] {
        let at = f(end)?;
        if at < fx {
            (x, fx) = (end, at);
        }
    }
    Ok((x, fx))
}

type Equations<'a> = dyn FnMut(&[f64], &mut [f64], &mut [f64]) -> Result<(), Fault> + 'a;

/// Newton's method for as many equations as there are unknowns. `f` gives
/// the values and their Jacobian.
pub fn roots(
    f: &mut Equations,
    start: &[f64],
) -> Result<Vec<f64>, Fault> {
    let n = start.len();
    let mut x = start.to_vec();
    let (mut y, mut jac) = (vec![0.0; n], vec![0.0; n * n]);
    f(&x, &mut y, &mut jac)?;
    let size = |y: &[f64]| y.iter().map(|v| v * v).sum::<f64>().sqrt();
    let first = size(&y).max(f64::MIN_POSITIVE);
    for _ in 0..200 {
        if size(&y) == 0.0 {
            return Ok(x);
        }
        let Some(lu) = Lu::new(n, |i, j| jac[i * n + j]) else {
            return Ok(fail("the equations do not settle where the unknowns are, since they stop depending on one of them")?);
        };
        let mut step = y.clone();
        lu.solve(&mut step);
        let mut share = 1.0;
        let was = size(&y);
        loop {
            let next: Vec<f64> = x.iter().zip(&step).map(|(x, s)| x - share * s).collect();
            let (mut y2, mut jac2) = (vec![0.0; n], vec![0.0; n * n]);
            let better = match f(&next, &mut y2, &mut jac2) {
                Ok(()) => size(&y2) < was * (1.0 - 1e-4 * share),
                Err(Fault::Miss) => return Err(Fault::Miss),
                Err(_) => false,
            };
            if better {
                let still = x.iter().zip(&next).all(|(a, b)| (a - b).abs() <= 4.0 * f64::EPSILON * b.abs());
                (x, y, jac) = (next, y2, jac2);
                if still {
                    return Ok(x);
                }
                break;
            }
            share *= 0.5;
            if share < 1e-10 {
                if was <= 1e-9 * first.max(1.0) {
                    return Ok(x);
                }
                let message = format!("no root found. The search stopped where the equations miss by {was:.3e}");
                return Err(Error::new(message, 0).hint("start nearer to the answer").into());
            }
        }
    }
    let message = format!("no root found in 200 rounds. The equations still miss by {:.3e}", size(&y));
    Err(Error::new(message, 0).hint("start nearer to the answer").into())
}

pub struct Least {
    pub at: Vec<f64>,
    pub value: f64,
    pub converged: bool,
    pub rounds: usize,
    pub trouble: String,
}

/// What a search is for: a cost and, where they can be had, its slopes. A
/// point the cost has no answer for is one to keep away from.
pub trait Goal {
    fn cost(&mut self, x: &[f64]) -> Result<Option<f64>, Error>;
    fn slopes(&mut self, x: &[f64], grad: &mut [f64]) -> Result<Option<f64>, Error>;
}

fn clamp(x: f64, low: f64, high: f64) -> f64 {
    x.max(low).min(high)
}

/// Broyden, Fletcher, Goldfarb and Shanno's method on the coordinates that no
/// bound holds back.
pub fn descend(goal: &mut dyn Goal, start: &[f64], low: &[f64], high: &[f64], most: usize) -> Result<Least, Error> {
    let n = start.len();
    let scale: Vec<f64> = start.iter().map(|x| if *x == 0.0 { 1.0 } else { x.abs() }).collect();
    let mut x: Vec<f64> = (0..n).map(|i| clamp(start[i], low[i], high[i])).collect();
    let mut g = vec![0.0; n];
    let Some(mut value) = goal.slopes(&x, &mut g)? else {
        return Err(Error::new("the function has no finite value where the search starts", 0));
    };
    let mut bend: Vec<f64> = vec![0.0; n * n];
    let restart = |bend: &mut Vec<f64>, g: &[f64]| {
        let k = (0..n).map(|i| (g[i] * scale[i]).powi(2)).sum::<f64>().sqrt().max(1e-300);
        (0..n * n).for_each(|k2| bend[k2] = if k2 / n == k2 % n { k } else { 0.0 });
    };
    restart(&mut bend, &g);
    let mut learnt = false;
    let mut small = 0;
    for round in 0..most {
        let held = |i: usize| (x[i] <= low[i] && g[i] > 0.0) || (x[i] >= high[i] && g[i] < 0.0);
        let free: Vec<usize> = (0..n).filter(|i| !held(*i)).collect();
        let slope = free.iter().map(|i| (g[*i] * scale[*i].max(x[*i].abs())).abs()).fold(0.0, f64::max);
        if slope <= 1e-9 * value.abs().max(1e-6) || free.is_empty() {
            return Ok(Least { at: x, value, converged: true, rounds: round, trouble: String::new() });
        }
        let m = free.len();
        let mut step: Vec<f64> = free.iter().map(|i| -g[*i] * scale[*i]).collect();
        match Lu::new(m, |a, b| bend[free[a] * n + free[b]]) {
            Some(lu) => lu.solve(&mut step),
            None => restart(&mut bend, &g),
        }
        let down: f64 = free.iter().zip(&step).map(|(i, s)| g[*i] * scale[*i] * s).sum();
        if !(down < 0.0) {
            if !learnt {
                break;
            }
            restart(&mut bend, &g);
            learnt = false;
            continue;
        }
        let mut share = 1.0;
        let mut found = None;
        for _ in 0..60 {
            let mut next = x.clone();
            for (i, s) in free.iter().zip(&step) {
                next[*i] = clamp(x[*i] + share * s * scale[*i], low[*i], high[*i]);
            }
            if next == x {
                break;
            }
            let fall: f64 = (0..n).map(|i| g[i] * (next[i] - x[i])).sum();
            if let Some(v) = goal.cost(&next)? {
                if v <= value + 1e-4 * fall.min(0.0) {
                    found = Some((next, v));
                    break;
                }
                // The parabola through what is known has its foot here.
                let guess = -0.5 * share * down / ((v - value) / share - down);
                share = if guess.is_finite() { clamp(guess, 0.1 * share, 0.5 * share) } else { 0.1 * share };
            } else {
                share *= 0.1;
            }
        }
        let Some((next, _)) = found else {
            if learnt {
                restart(&mut bend, &g);
                learnt = false;
                continue;
            }
            let near = slope <= 1e-5 * value.abs().max(1e-3);
            let trouble = if near { String::new() } else { "no step from here makes it smaller, though it still has a slope".into() };
            return Ok(Least { at: x, value, converged: near, rounds: round, trouble });
        };
        let mut g2 = vec![0.0; n];
        let Some(value2) = goal.slopes(&next, &mut g2)? else {
            return Err(Error::new("the function has a value at a point where its slope has none", 0));
        };
        let s: Vec<f64> = (0..n).map(|i| (next[i] - x[i]) / scale[i]).collect();
        let y: Vec<f64> = (0..n).map(|i| (g2[i] - g[i]) * scale[i]).collect();
        let sy: f64 = s.iter().zip(&y).map(|(a, b)| a * b).sum();
        let yy: f64 = y.iter().map(|b| b * b).sum();
        if sy > 1e-12 * (yy * s.iter().map(|a| a * a).sum::<f64>()).sqrt() {
            if !learnt {
                let k = yy / sy;
                (0..n * n).for_each(|q| bend[q] = if q / n == q % n { k } else { 0.0 });
                learnt = true;
            }
            let bs: Vec<f64> = (0..n).map(|i| (0..n).map(|j| bend[i * n + j] * s[j]).sum()).collect();
            let sbs: f64 = s.iter().zip(&bs).map(|(a, b)| a * b).sum();
            for i in 0..n {
                for j in 0..n {
                    bend[i * n + j] += y[i] * y[j] / sy - bs[i] * bs[j] / sbs;
                }
            }
        }
        let gain = value - value2;
        (x, g, value) = (next, g2, value2);
        small = if gain <= 1e-13 * value.abs().max(1e-300) { small + 1 } else { 0 };
        if small >= 3 {
            return Ok(Least { at: x, value, converged: true, rounds: round + 1, trouble: String::new() });
        }
    }
    let trouble = format!("still falling after {most} rounds");
    Ok(Least { at: x, value, converged: false, rounds: most, trouble })
}

/// Nelder and Mead's simplex, with Gao and Han's coefficients, which suit
/// more than a few unknowns. It starts again from where it stops until that
/// gains nothing, because a flattened simplex stops short.
pub fn simplex(goal: &mut dyn Goal, start: &[f64], low: &[f64], high: &[f64], most: usize) -> Result<Least, Error> {
    let n = start.len();
    let d = n.max(2) as f64;
    let (stretch, shrink_in, shrink) = (1.0 + 2.0 / d, 0.75 - 0.5 / d, 1.0 - 1.0 / d);
    let mut at: Vec<f64> = (0..n).map(|i| clamp(start[i], low[i], high[i])).collect();
    let Some(mut value) = goal.cost(&at)? else {
        return Err(Error::new("the function has no finite value where the search starts", 0));
    };
    let mut rounds = 0;
    let mut ask = |x: &mut Vec<f64>| -> Result<f64, Error> {
        x.iter_mut().enumerate().for_each(|(i, x)| *x = clamp(*x, low[i], high[i]));
        Ok(goal.cost(x)?.unwrap_or(f64::INFINITY))
    };
    loop {
        let mut points = vec![(value, at.clone())];
        for i in 0..n {
            let mut x = at.clone();
            let step = if x[i] == 0.0 { 0.1 } else { 0.1 * x[i].abs() };
            x[i] += if x[i] + step > high[i] { -step } else { step };
            points.push((ask(&mut x)?, x));
        }
        let mut done = false;
        while rounds < most {
            rounds += 1;
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (best, worst) = (points[0].0, points[n].0);
            let wide = (0..n).all(|i| {
                let far = points.iter().map(|p| (p.1[i] - points[0].1[i]).abs()).fold(0.0, f64::max);
                far <= 1e-9 * points[0].1[i].abs().max(1e-9)
            });
            if wide || (worst - best).abs() <= 1e-15 * best.abs() {
                done = true;
                break;
            }
            let centre: Vec<f64> = (0..n).map(|i| points[..n].iter().map(|p| p.1[i]).sum::<f64>() / n as f64).collect();
            let along = |k: f64| -> Vec<f64> { (0..n).map(|i| centre[i] + k * (centre[i] - points[n].1[i])).collect() };
            let mut across = along(1.0);
            let there = ask(&mut across)?;
            if there < best {
                let mut far = along(stretch);
                let v = ask(&mut far)?;
                points[n] = if v < there { (v, far) } else { (there, across) };
                continue;
            }
            if there < points[n - 1].0 {
                points[n] = (there, across);
                continue;
            }
            let mut near = along(if there < worst { shrink_in } else { -shrink_in });
            let v = ask(&mut near)?;
            if v < there.min(worst) {
                points[n] = (v, near);
                continue;
            }
            let first = points[0].1.clone();
            for p in &mut points[1..] {
                p.1.iter_mut().zip(&first).for_each(|(x, b)| *x = b + shrink * (*x - b));
                p.0 = ask(&mut p.1)?;
            }
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let gain = value - points[0].0;
        (value, at) = points.swap_remove(0);
        if !done {
            let trouble = format!("still falling after {most} rounds");
            return Ok(Least { at, value, converged: false, rounds, trouble });
        }
        if gain <= 1e-10 * value.abs() + 1e-300 {
            return Ok(Least { at, value, converged: true, rounds, trouble: String::new() });
        }
    }
}

/// Kronrod's 21 points, the ten that Gauss shares being the odd ones. From
/// QUADPACK's `qk21`.
const NODES: [f64; 11] = [
    0.995657163025808080735527280689003,
    0.973906528517171720077964012084452,
    0.930157491355708226001207180059508,
    0.865063366688984510732096688423493,
    0.780817726586416897063717578345042,
    0.679409568299024406234327365114874,
    0.562757134668604683339000099272694,
    0.433395394129247190799265943165784,
    0.294392862701460198131126603103866,
    0.148874338981631210884826001129720,
    0.0,
];
const KRONROD: [f64; 11] = [
    0.011694638867371874278064396062192,
    0.032558162307964727478818972459390,
    0.054755896574351996031381300244580,
    0.075039674810919952767043140916190,
    0.093125454583697605535065465083366,
    0.109387158802297641899210590325805,
    0.123491976262065851077958109585166,
    0.134709217311473325928054001771707,
    0.142775938577060080797094273138717,
    0.147739104901338491374841515972068,
    0.149445554002916905664936468389821,
];
const GAUSS: [f64; 5] = [
    0.066671344308688137593568809893332,
    0.149451349150580593145871339657500,
    0.219086362515982043995534934228163,
    0.269266719309996355091226921569469,
    0.295524224714752870173815619188769,
];

pub type Curve<'a, T> = &'a mut dyn FnMut(T) -> Result<T, Fault>;

/// The area under a curve and how far off it may be. An end may be infinite.
pub fn area<T: Real>(f: Curve<T>, low: T, high: T, rtol: f64, atol: f64) -> Result<(T, f64), Fault> {
    let (a, b) = (low.get(), high.get());
    if a == b {
        return Ok((T::of(0.0), 0.0));
    }
    if a.is_finite() && b.is_finite() {
        return adapt(&mut |u| f(low + (high - low) * u), high - low, rtol, atol);
    }
    // The whole line in two halves that meet at 0, and a half-line folded
    // into (0, 1] by x = end + (1 - u) / u.
    if a.is_infinite() && b.is_infinite() {
        let (left, e1) = area(f, low, T::of(0.0), rtol, atol)?;
        let (right, e2) = area(f, T::of(0.0), high, rtol, atol)?;
        return Ok((left + right, e1 + e2));
    }
    let (end, way) = if b.is_infinite() { (low, b.signum()) } else { (high, a.signum()) };
    let sign = if b.is_infinite() { way } else { -way };
    adapt(
        &mut |u: T| {
            let x = end + (T::of(1.0) - u) / u * way;
            Ok(f(x)? / (u * u))
        },
        T::of(sign),
        rtol,
        atol,
    )
}

fn adapt<T: Real>(f: Curve<T>, width: T, rtol: f64, atol: f64) -> Result<(T, f64), Fault> {
    let mut rule = |from: f64, to: f64| -> Result<(T, f64), Fault> {
        let (mid, half) = (0.5 * (from + to), 0.5 * (to - from));
        let (mut kronrod, mut gauss, mut size) = (T::of(0.0), 0.0, 0.0);
        for (i, node) in NODES.iter().enumerate() {
            for side in [-1.0, 1.0] {
                if *node == 0.0 && side > 0.0 {
                    continue;
                }
                let y = f(T::of(mid + side * half * node))?;
                if !y.get().is_finite() {
                    return Ok(fail("the function under the integral has a value that is not finite")?);
                }
                kronrod = kronrod + y * (KRONROD[i] * half);
                size += y.get().abs() * KRONROD[i] * half;
                if i % 2 == 1 {
                    gauss += y.get() * GAUSS[i / 2] * half;
                }
            }
        }
        let off = (kronrod.get() - gauss).abs();
        // QUADPACK's estimate, which allows for the rule doing far better
        // than the one it is compared with.
        let error = if size > 0.0 { size * (200.0 * off / size).powf(1.5).min(1.0) } else { off };
        Ok((kronrod, error.max(size * 5e-15)))
    };
    let (v, e) = rule(0.0, 1.0)?;
    let mut parts = vec![(e, 0.0, 1.0, v)];
    for _ in 0..2000 {
        let total: f64 = parts.iter().map(|p| p.3.get()).sum();
        let error: f64 = parts.iter().map(|p| p.0).sum();
        let scale = width.get().abs();
        let rounding = parts.iter().map(|p| p.3.get().abs()).sum::<f64>() * 2e-14;
        if error <= (rtol * total.abs()).max(atol / scale).max(rounding) {
            let sum = parts.iter().fold(T::of(0.0), |acc, p| acc + p.3);
            return Ok((sum * width, error * scale));
        }
        let worst = (0..parts.len()).max_by(|i, j| parts[*i].0.total_cmp(&parts[*j].0)).unwrap_or(0);
        let (_, from, to, _) = parts.swap_remove(worst);
        let mid = 0.5 * (from + to);
        if mid <= from || mid >= to {
            break;
        }
        for (from, to) in [(from, mid), (mid, to)] {
            let (v, e) = rule(from, to)?;
            parts.push((e, from, to, v));
        }
    }
    Err(Error::new("the integral does not settle, so the area may have no end", 0)
        .hint("split it where the function jumps or runs off to infinity")
        .into())
}
