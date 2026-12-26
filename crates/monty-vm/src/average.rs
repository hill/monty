//! Averages and spreads of plain numbers, one version for the builtins, the
//! methods and the `stats` package, so that all three give the same answer.

pub fn mean(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    let rough = xs.iter().sum::<f64>() / n;
    if !rough.is_finite() {
        return xs.iter().map(|x| x / n).sum();
    }
    // The residuals sum to the rounding error of the first pass.
    rough + xs.iter().map(|x| x - rough).sum::<f64>() / n
}

/// The mean of (x - centre)^power.
pub fn moment(xs: &[f64], centre: f64, power: i32) -> f64 {
    xs.iter().map(|x| (x - centre).powi(power)).sum::<f64>() / xs.len() as f64
}

/// Divides by n - 1.
pub fn variance(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    moment(xs, mean(xs), 2) * n / (n - 1.0)
}

/// The total after each number, carrying the rounding error along so the last
/// one is what `sum` gives.
pub fn running(xs: &[f64]) -> Vec<f64> {
    let (mut total, mut lost) = (0.0f64, 0.0f64);
    xs.iter()
        .map(|x| {
            let t = total + x;
            lost += if total.abs() >= x.abs() { (total - t) + x } else { (x - t) + total };
            total = t;
            if lost.is_finite() { total + lost } else { total }
        })
        .collect()
}

pub fn sd(xs: &[f64]) -> f64 {
    variance(xs).sqrt()
}

pub fn sorted(xs: &[f64]) -> Vec<f64> {
    let mut v = xs.to_vec();
    v.sort_unstable_by(f64::total_cmp);
    v
}

/// Hyndman and Fan's type 7, the default of R and numpy.
pub fn quantile_sorted(v: &[f64], q: f64) -> f64 {
    let at = q * (v.len() - 1) as f64;
    let below = at.floor() as usize;
    let above = (below + 1).min(v.len() - 1);
    v[below] + (at - below as f64) * (v[above] - v[below])
}

pub fn median(xs: &[f64]) -> f64 {
    quantile_sorted(&sorted(xs), 0.5)
}
