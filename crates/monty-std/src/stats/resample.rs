//! Intervals and p-values from resampling, for any statistic a program can
//! write as a function.

use super::describe::{quantile_sorted, sorted};
use super::dist;
use super::{fail, need, Estimate, Test};
use monty_vm::native::Host;
use monty_vm::{Result, Value};

fn measure(host: &mut dyn Host, f: &Value, lists: &[Vec<f64>]) -> Result<f64> {
    let args: Vec<Value> = lists.iter().map(|l| Value::nums(l.clone())).collect();
    let x = host.call(f, &args)?.as_num()?;
    if x.is_finite() { Ok(x) } else { fail("the statistic of a resample is not a finite number") }
}

fn redraw(host: &mut dyn Host, xs: &[f64]) -> Vec<f64> {
    (0..xs.len()).map(|_| xs[(host.random() * xs.len() as f64) as usize]).collect()
}

fn enough(rounds: usize) -> Result<()> {
    match rounds {
        100..=10_000_000 => Ok(()),
        _ => fail(format!("resampling wants from 100 to 10000000 rounds, not {rounds}")),
    }
}

/// Efron's bias-corrected and accelerated interval.
pub fn bootstrap(host: &mut dyn Host, xs: &[f64], f: &Value, rounds: usize, level: f64) -> Result<Estimate> {
    need(xs, 2, "a bootstrap")?;
    enough(rounds)?;
    let seen = measure(host, f, &[xs.to_vec()])?;
    let mut draws = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let sample = redraw(host, xs);
        draws.push(measure(host, f, &[sample])?);
    }
    draws.sort_unstable_by(f64::total_cmp);
    if draws[0] == draws[rounds - 1] {
        return Ok(Estimate::new("statistic", seen, draws[0], draws[0], level));
    }
    let below = draws.iter().filter(|d| **d < seen).count() as f64;
    let ties = draws.iter().filter(|d| **d == seen).count() as f64;
    let share = ((below + ties / 2.0) / rounds as f64).clamp(0.5 / rounds as f64, 1.0 - 0.5 / rounds as f64);
    let bias = dist::normal_quantile(share);
    let mut left_out = Vec::with_capacity(xs.len());
    for i in 0..xs.len() {
        let mut rest = xs.to_vec();
        rest.remove(i);
        left_out.push(measure(host, f, &[rest])?);
    }
    let centre = super::describe::mean(&left_out);
    let cubes: f64 = left_out.iter().map(|x| (centre - x).powi(3)).sum();
    let squares: f64 = left_out.iter().map(|x| (centre - x).powi(2)).sum();
    let bend = if squares > 0.0 { cubes / (6.0 * squares.powf(1.5)) } else { 0.0 };
    let end = |p: f64| {
        let z = bias + dist::normal_quantile(p);
        quantile_sorted(&draws, dist::normal(bias + z / (1.0 - bend * z)).0)
    };
    let alpha = (1.0 - level) / 2.0;
    Ok(Estimate::new("statistic", seen, end(alpha), end(1.0 - alpha), level))
}

/// Shuffles who belongs to which group. The one observed arrangement counts
/// among the shuffles, so p is never 0.
pub fn permutation(
    host: &mut dyn Host,
    a: &[f64],
    b: &[f64],
    f: &Value,
    rounds: usize,
    level: f64,
) -> Result<Test> {
    need(a, 1, "each group of a permutation test")?;
    need(b, 1, "each group of a permutation test")?;
    enough(rounds)?;
    let seen = measure(host, f, &[a.to_vec(), b.to_vec()])?;
    let mut pooled: Vec<f64> = a.iter().chain(b).copied().collect();
    let mut shuffled = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        for i in (1..pooled.len()).rev() {
            pooled.swap(i, (host.random() * (i + 1) as f64) as usize);
        }
        shuffled.push(measure(host, f, &[pooled[..a.len()].to_vec(), pooled[a.len()..].to_vec()])?);
    }
    let slack = 1e-12 * seen.abs();
    let above = shuffled.iter().filter(|s| **s >= seen - slack).count() as f64;
    let below = shuffled.iter().filter(|s| **s <= seen + slack).count() as f64;
    let p = (2.0 * (above.min(below) + 1.0) / (rounds as f64 + 1.0)).min(1.0);
    let mut draws = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let (x, y) = (redraw(host, a), redraw(host, b));
        draws.push(measure(host, f, &[x, y])?);
    }
    let draws = sorted(&draws);
    let alpha = (1.0 - level) / 2.0;
    Ok(Test {
        name: "Permutation test",
        statistic: seen,
        df: None,
        p,
        effect: Estimate::new(
            "statistic",
            seen,
            quantile_sorted(&draws, alpha),
            quantile_sorted(&draws, 1.0 - alpha),
            level,
        ),
        standard: None,
    })
}
