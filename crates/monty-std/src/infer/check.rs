//! Whether chains mixed, as in Vehtari, Gelman, Simpson, Carpenter and
//! Bürkner, "Rank-normalization, folding, and localization" (2021), and how
//! well a model predicts what it has not seen, as in Vehtari, Gelman and
//! Gabry, "Practical Bayesian model evaluation" (2017).

use crate::solve::lu::Complex;
use crate::solve::wave::fft;
use crate::stats::describe::{quantile_sorted, sorted};
use crate::stats::dist::normal_quantile;

type Chains = Vec<Vec<f64>>;

fn mean(x: &[f64]) -> f64 {
    x.iter().sum::<f64>() / x.len() as f64
}

fn variance(x: &[f64]) -> f64 {
    let m = mean(x);
    x.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (x.len() as f64 - 1.0)
}

fn split(chains: &[Vec<f64>]) -> Chains {
    chains
        .iter()
        .flat_map(|c| {
            let half = c.len() / 2;
            [c[..half].to_vec(), c[c.len() - half..].to_vec()]
        })
        .collect()
}

/// Each number's place among all of them, as a normal score. Equal numbers
/// share their mean place.
fn scores(chains: &[Vec<f64>]) -> Chains {
    let all: Vec<f64> = chains.concat();
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| all[*a].total_cmp(&all[*b]));
    let mut rank = vec![0.0; all.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && all[order[j + 1]] == all[order[i]] {
            j += 1;
        }
        (i..=j).for_each(|k| rank[order[k]] = (i + j) as f64 / 2.0 + 1.0);
        i = j + 1;
    }
    let n = all.len() as f64;
    let z: Vec<f64> = rank.iter().map(|r| normal_quantile((r - 0.375) / (n + 0.25))).collect();
    z.chunks(chains[0].len()).map(<[f64]>::to_vec).collect()
}

fn plain_rhat(chains: &[Vec<f64>]) -> f64 {
    let n = chains[0].len() as f64;
    let within = mean(&chains.iter().map(|c| variance(c)).collect::<Vec<_>>());
    let between = variance(&chains.iter().map(|c| mean(c)).collect::<Vec<_>>());
    if within == 0.0 {
        return if between == 0.0 { 1.0 } else { f64::INFINITY };
    }
    (((n - 1.0) / n * within + between) / within).sqrt()
}

/// The larger of the bulk's and the folded draws', which sees chains that
/// agree on the middle and not on the spread.
pub fn rhat(chains: &[Vec<f64>]) -> f64 {
    let halves = split(chains);
    let middle = quantile_sorted(&sorted(&halves.concat()), 0.5);
    let folded: Chains = halves.iter().map(|c| c.iter().map(|x| (x - middle).abs()).collect()).collect();
    plain_rhat(&scores(&halves)).max(plain_rhat(&scores(&folded)))
}

fn covariances(x: &[f64]) -> Vec<f64> {
    let (n, m) = (x.len(), mean(x));
    let mut z: Vec<Complex> = x.iter().map(|x| Complex(x - m, 0.0)).collect();
    z.resize((2 * n).next_power_of_two(), Complex(0.0, 0.0));
    let size = z.len() as f64;
    fft(&mut z, false);
    z.iter_mut().for_each(|c| *c = Complex(c.0 * c.0 + c.1 * c.1, 0.0));
    fft(&mut z, true);
    z[..n].iter().map(|c| c.0 / size / n as f64).collect()
}

/// Geyer's sum over the lags that still tell something.
fn plain_ess(chains: &[Vec<f64>]) -> f64 {
    let (m, n) = (chains.len() as f64, chains[0].len());
    let total = m * n as f64;
    let lags: Vec<Vec<f64>> = chains.iter().map(|c| covariances(c)).collect();
    let nf = n as f64;
    let within = lags.iter().map(|l| l[0]).sum::<f64>() / m * nf / (nf - 1.0);
    let mut whole = within * (nf - 1.0) / nf;
    if chains.len() > 1 {
        whole += variance(&chains.iter().map(|c| mean(c)).collect::<Vec<_>>());
    }
    if !(whole > 0.0) {
        return total;
    }
    let rho = |t: usize| 1.0 - (within - lags.iter().map(|l| l[t]).sum::<f64>() / m * nf / (nf - 1.0)) / whole;
    let (mut sum, mut last, mut t) = (0.0, f64::INFINITY, 0);
    while t + 1 < n {
        let pair = if t == 0 { 1.0 + rho(1) } else { rho(t) + rho(t + 1) };
        if pair < 0.0 {
            break;
        }
        last = pair.min(last);
        sum += last;
        t += 2;
    }
    let tau = (2.0 * sum - 1.0).max(1.0 / total.log10());
    total / tau
}

pub fn bulk(chains: &[Vec<f64>]) -> f64 {
    plain_ess(&scores(&split(chains)))
}

/// The worse of the two ends, at 5% and 95%.
pub fn tail(chains: &[Vec<f64>]) -> f64 {
    let halves = split(chains);
    let all = sorted(&halves.concat());
    [0.05, 0.95]
        .map(|p| {
            let at = quantile_sorted(&all, p);
            let below: Chains =
                halves.iter().map(|c| c.iter().map(|x| f64::from(*x <= at)).collect()).collect();
            plain_ess(&below)
        })
        .into_iter()
        .fold(f64::INFINITY, f64::min)
}

/// How many independent draws the mean of a positive number is worth, as a
/// share of the draws.
pub fn share(chains: &[Vec<f64>]) -> f64 {
    let total = chains.iter().map(Vec::len).sum::<usize>() as f64;
    (plain_ess(&split(chains)) / total).min(1.0)
}

pub fn log_sum(x: &[f64]) -> f64 {
    let top = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !top.is_finite() { top } else { top + x.iter().map(|x| (x - top).exp()).sum::<f64>().ln() }
}

/// The generalised Pareto that fits numbers in order, by Zhang and Stephens.
fn pareto(x: &[f64]) -> (f64, f64) {
    let n = x.len();
    let nf = n as f64;
    let tries = 30 + nf.sqrt() as usize;
    let quarter = x[(nf / 4.0 + 0.5).floor() as usize - 1];
    let b: Vec<f64> = (1..=tries)
        .map(|i| 1.0 / x[n - 1] + (1.0 - (tries as f64 / (i as f64 - 0.5)).sqrt()) / (3.0 * quarter))
        .collect();
    let shape = |b: f64| x.iter().map(|x| (-b * x).ln_1p()).sum::<f64>() / nf;
    let log: Vec<f64> = b
        .iter()
        .map(|b| {
            let k = shape(*b);
            nf * ((-b / k).ln() - k - 1.0)
        })
        .collect();
    let total = log_sum(&log);
    let at = b.iter().zip(&log).map(|(b, l)| b * (l - total).exp()).sum::<f64>();
    let k = shape(at);
    let sigma = -k / at;
    // A weak pull to 0.5, worth ten draws.
    ((k * nf + 5.0) / (nf + 10.0), sigma)
}

pub struct Left {
    pub elpd: f64,
    pub k: f64,
}

/// What the model expects of one observation without it, by smoothing the
/// largest importance weights. `logs` is its log density at each draw.
pub fn leave_out(logs: &[f64], share: f64) -> Left {
    let s = logs.len();
    let mut w: Vec<f64> = logs.iter().map(|l| -l).collect();
    let top = w.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    w.iter_mut().for_each(|w| *w -= top);
    let count = (0.2 * s as f64).min(3.0 * (s as f64 / share).sqrt()).ceil() as usize;
    let mut order: Vec<usize> = (0..s).collect();
    order.sort_by(|a, b| w[*a].total_cmp(&w[*b]));
    let mut k = f64::INFINITY;
    if count >= 5 && count < s {
        let cut = w[order[s - count - 1]];
        let ends: Vec<f64> = order[s - count..].iter().map(|i| w[*i].exp() - cut.exp()).collect();
        if ends[count - 1] - ends[0] > 1e-300 && ends[0] >= 0.0 {
            let (shape, sigma) = pareto(&ends);
            k = shape;
            if k.is_finite() {
                for (j, i) in order[s - count..].iter().enumerate() {
                    let p = (j as f64 + 0.5) / count as f64;
                    let q = if k == 0.0 { -(-p).ln_1p() } else { ((-k * (-p).ln_1p()).exp_m1()) / k };
                    w[*i] = (cut.exp() + sigma * q).ln().min(0.0);
                }
            }
        } else {
            // Weights that are all alike need no help.
            k = 0.0;
        }
    }
    let total = log_sum(&w);
    let both: Vec<f64> = w.iter().zip(logs).map(|(w, l)| w + l).collect();
    Left { elpd: log_sum(&both) - total, k }
}

#[cfg(test)]
mod tests {
    use super::super::nuts::Random;
    use super::*;

    /// Chains in which each draw keeps `rho` of the one before.
    fn chains(rho: f64, shift: [f64; 4], wide: [f64; 4]) -> Chains {
        let mut r = Random::new(3);
        (0..4)
            .map(|c| {
                let mut x = 0.0;
                (0..5000)
                    .map(|_| {
                        x = rho * x + (1.0 - rho * rho).sqrt() * normal_quantile(r.uniform());
                        shift[c] + wide[c] * x
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_chain_with_memory_is_worth_what_theory_says() {
        for rho in [-0.3_f64, 0.0, 0.5, 0.9] {
            let want = 20_000.0 * (1.0 - rho) / (1.0 + rho);
            let got = bulk(&chains(rho, [0.0; 4], [1.0; 4]));
            assert!((got / want - 1.0).abs() < 0.15, "{rho} {got} {want}");
        }
    }

    #[test]
    fn chains_apart_in_place_or_in_spread_are_seen() {
        assert!(rhat(&chains(0.3, [0.0; 4], [1.0; 4])) < 1.005);
        assert!(rhat(&chains(0.3, [0.0, 0.0, 0.0, 1.0], [1.0; 4])) > 1.05);
        assert!(rhat(&chains(0.3, [0.0; 4], [1.0, 1.0, 1.0, 3.0])) > 1.05);
    }

    #[test]
    fn a_pareto_gives_its_shape_back() {
        let mut r = Random::new(5);
        let mut x: Vec<f64> = (0..4000).map(|_| ((-0.5 * (1.0 - r.uniform()).ln()).exp_m1()) / 0.5).collect();
        x.sort_by(f64::total_cmp);
        let (k, sigma) = pareto(&x);
        assert!((k - 0.5).abs() < 0.06 && (sigma - 1.0).abs() < 0.1, "{k} {sigma}");
    }
}
