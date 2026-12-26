//! Summaries of a list of numbers. Callers have already checked that every
//! number is finite and that there are enough of them.

use monty_vm::average::moment;
pub use monty_vm::average::{mean, median, quantile_sorted, sd, sorted, variance};

pub fn skew(xs: &[f64]) -> f64 {
    let m = mean(xs);
    moment(xs, m, 3) / moment(xs, m, 2).powf(1.5)
}

/// Excess over a normal's 3.
pub fn kurtosis(xs: &[f64]) -> f64 {
    let m = mean(xs);
    moment(xs, m, 4) / moment(xs, m, 2).powi(2) - 3.0
}

pub fn mad(xs: &[f64]) -> f64 {
    let m = median(xs);
    median(&xs.iter().map(|x| (x - m).abs()).collect::<Vec<_>>())
}

/// Ranks from 1, tied values sharing their mean rank, with the size of every
/// run of ties.
pub fn ranks(xs: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let mut order: Vec<usize> = (0..xs.len()).collect();
    order.sort_unstable_by(|&a, &b| xs[a].total_cmp(&xs[b]));
    let mut out = vec![0.0; xs.len()];
    let mut ties = Vec::new();
    let mut i = 0;
    while i < order.len() {
        let mut j = i + 1;
        while j < order.len() && xs[order[j]] == xs[order[i]] {
            j += 1;
        }
        let rank = (i + 1 + j) as f64 / 2.0;
        order[i..j].iter().for_each(|&k| out[k] = rank);
        if j - i > 1 {
            ties.push((j - i) as f64);
        }
        i = j;
    }
    (out, ties)
}

pub fn pearson(xs: &[f64], ys: &[f64]) -> f64 {
    let (mx, my) = (mean(xs), mean(ys));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xs.iter().zip(ys) {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
    }
    (sxy / (sxx.sqrt() * syy.sqrt())).clamp(-1.0, 1.0)
}

pub fn spearman(xs: &[f64], ys: &[f64]) -> f64 {
    pearson(&ranks(xs).0, &ranks(ys).0)
}

pub struct Kendall {
    pub tau: f64,
    /// Concordant less discordant pairs.
    pub score: f64,
    /// The variance of the score when the two lists are unrelated.
    pub variance: f64,
}

/// Tau-b by Knight's method, which counts discordant pairs as the swaps of a
/// merge sort and so takes n log n steps.
pub fn kendall(xs: &[f64], ys: &[f64]) -> Kendall {
    let n = xs.len() as f64;
    let mut order: Vec<usize> = (0..xs.len()).collect();
    order.sort_unstable_by(|&a, &b| xs[a].total_cmp(&xs[b]).then(ys[a].total_cmp(&ys[b])));
    let mut joint = 0.0;
    let mut run = 1.0;
    for w in order.windows(2) {
        if xs[w[0]] == xs[w[1]] && ys[w[0]] == ys[w[1]] {
            joint += run;
            run += 1.0;
        } else {
            run = 1.0;
        }
    }
    let mut column: Vec<f64> = order.iter().map(|&i| ys[i]).collect();
    let swaps = count_swaps(&mut column);
    let (tx, ty) = (ranks(xs).1, ranks(ys).1);
    let over = |ties: &[f64]| ties.iter().map(|&t| t * (t - 1.0) / 2.0).sum::<f64>();
    let total = n * (n - 1.0) / 2.0;
    let (x_ties, y_ties) = (over(&tx), over(&ty));
    let score = total - x_ties - y_ties + joint - 2.0 * swaps;
    let tau = score / ((total - x_ties).sqrt() * (total - y_ties).sqrt());
    let spread = |t: f64| t * (t - 1.0) * (2.0 * t + 5.0);
    let triple = |t: f64| t * (t - 1.0) * (t - 2.0);
    let mut variance = (spread(n)
        - tx.iter().map(|&t| spread(t)).sum::<f64>()
        - ty.iter().map(|&t| spread(t)).sum::<f64>())
        / 18.0
        + 2.0 * x_ties * y_ties / (n * (n - 1.0));
    if n > 2.0 {
        variance += tx.iter().map(|&t| triple(t)).sum::<f64>() * ty.iter().map(|&t| triple(t)).sum::<f64>()
            / (9.0 * triple(n));
    }
    Kendall { tau: tau.clamp(-1.0, 1.0), score, variance }
}

/// Sorts the list and returns how many pairs were out of order.
fn count_swaps(v: &mut [f64]) -> f64 {
    let n = v.len();
    if n < 2 {
        return 0.0;
    }
    let (left, right) = v.split_at_mut(n / 2);
    let mut swaps = count_swaps(left) + count_swaps(right);
    let mut merged = Vec::with_capacity(n);
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if right[j] < left[i] {
            swaps += (left.len() - i) as f64;
            merged.push(right[j]);
            j += 1;
        } else {
            merged.push(left[i]);
            i += 1;
        }
    }
    merged.extend_from_slice(&left[i..]);
    merged.extend_from_slice(&right[j..]);
    v.copy_from_slice(&merged);
    swaps
}
