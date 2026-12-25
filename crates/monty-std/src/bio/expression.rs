//! Gene expression: count tables, normalisation, and the two-group negative
//! binomial test of Love, Huber and Anders 2014 (DESeq2).

use super::io::{parse_num, utf8, Source};
use monty_vm::{Error, Result};
use rayon::prelude::*;
use std::collections::HashSet;

pub struct Counts {
    pub genes: Vec<String>,
    pub samples: Vec<String>,
    /// One row a gene, one column a sample.
    pub values: Vec<Vec<f64>>,
    /// Gene lengths in bases, when the file gives them.
    pub lengths: Option<Vec<f64>>,
}

impl Counts {
    pub fn new(genes: Vec<String>, samples: Vec<String>, values: Vec<Vec<f64>>) -> Result<Counts> {
        if genes.len() != values.len() {
            return Err(Error::new(format!("{} genes do not go with {} rows", genes.len(), values.len()), 0));
        }
        for (gene, row) in genes.iter().zip(&values) {
            if row.len() != samples.len() {
                return Err(Error::new(format!("'{gene}' has {} counts for {} samples", row.len(), samples.len()), 0));
            }
            if row.iter().any(|x| !(*x >= 0.0 && x.is_finite())) {
                return Err(Error::new(format!("'{gene}' has a count that is not 0 or more"), 0));
            }
        }
        let mut seen = HashSet::new();
        if let Some(twice) = genes.iter().chain(&samples).find(|n| !seen.insert(n.as_str())) {
            return Err(Error::new(format!("'{twice}' names two rows or columns"), 0));
        }
        Ok(Counts { genes, samples, values, lengths: None })
    }

    /// Reads a table with a header, tabs or commas between columns and the
    /// gene in the first. The six leading columns of featureCounts are
    /// understood, and give the gene lengths.
    pub fn read(path: &str) -> Result<Counts> {
        let mut src = Source::open(path)?;
        let header = loop {
            match src.next()? {
                None => return Err(src.fail("the file has no header line")),
                Some(line) if line.is_empty() || line[0] == b'#' => {}
                Some(line) => break utf8(line).into_owned(),
            }
        };
        let by = if header.contains('\t') { '\t' } else { ',' };
        let bare = |s: &str| s.trim().trim_matches('"').to_string();
        let mut columns: Vec<String> = header.split(by).map(bare).collect();
        let featured = columns.get(1..6).is_some_and(|c| *c == ["Chr", "Start", "End", "Strand", "Length"]);
        let skip = if featured { 6 } else { 1 };
        let (mut genes, mut values, mut lengths) = (Vec::new(), Vec::new(), Vec::new());
        while let Some(line) = src.next()? {
            if line.is_empty() {
                continue;
            }
            let line = utf8(line).into_owned();
            let fields: Vec<String> = line.split(by).map(bare).collect();
            // R writes a header with no name over the genes.
            if genes.is_empty() && fields.len() == columns.len() + 1 {
                columns.insert(0, String::new());
            }
            if fields.len() != columns.len() {
                return Err(src.fail(format!("the header has {} columns and this line {}", columns.len(), fields.len())));
            }
            let number = |f: &String| {
                parse_num(f.as_bytes())
                    .filter(|x| *x >= 0.0 && x.is_finite())
                    .ok_or_else(|| src.fail(format!("'{f}' is not a count")))
            };
            if featured {
                lengths.push(number(&fields[5])?);
            }
            values.push(fields[skip..].iter().map(number).collect::<Result<Vec<f64>>>()?);
            genes.push(fields[0].clone());
        }
        let mut out = Counts::new(genes, columns.split_off(skip), values)
            .map_err(|e| Error { message: format!("{path}: {}", e.message), ..e })?;
        out.lengths = featured.then_some(lengths);
        Ok(out)
    }

    /// The same genes and samples holding other numbers.
    pub fn with(&self, values: Vec<Vec<f64>>) -> Counts {
        Counts {
            genes: self.genes.clone(),
            samples: self.samples.clone(),
            values,
            lengths: self.lengths.clone(),
        }
    }

    fn totals(&self) -> Vec<f64> {
        (0..self.samples.len()).map(|j| self.values.iter().map(|r| r[j]).sum()).collect()
    }

    fn scaled(&self, by: &[f64]) -> Counts {
        let scale = |r: &Vec<f64>| r.iter().zip(by).map(|(x, s)| if *s > 0.0 { x / s } else { 0.0 }).collect();
        self.with(self.values.iter().map(scale).collect())
    }

    /// Counts per million reads.
    pub fn cpm(&self) -> Counts {
        self.scaled(&self.totals().iter().map(|t| t / 1e6).collect::<Vec<_>>())
    }

    /// Transcripts per million, of Wagner, Kin and Lynch 2012.
    pub fn tpm(&self, lengths: &[f64]) -> Result<Counts> {
        if lengths.len() != self.genes.len() || lengths.iter().any(|l| !(*l > 0.0)) {
            return Err(Error::new(format!("TPM wants a length above 0 for each of the {} genes", self.genes.len()), 0));
        }
        let rate = |(r, l): (&Vec<f64>, &f64)| r.iter().map(|x| x / l).collect();
        Ok(self.with(self.values.iter().zip(lengths).map(rate).collect()).cpm())
    }

    /// Anders and Huber 2010: the median, over genes, of a sample's count
    /// against the geometric mean across samples.
    pub fn size_factors(&self) -> Result<Vec<f64>> {
        let logs: Vec<(Vec<f64>, f64)> = self
            .values
            .iter()
            .filter(|r| r.iter().all(|x| *x > 0.0))
            .map(|r| {
                let l: Vec<f64> = r.iter().map(|x| x.ln()).collect();
                let mean = l.iter().sum::<f64>() / l.len() as f64;
                (l, mean)
            })
            .collect();
        if logs.is_empty() {
            return Err(Error::new("every gene has a zero in some sample, so there is no common reference", 0)
                .hint("drop the samples that have almost no reads"));
        }
        Ok((0..self.samples.len())
            .map(|j| median(logs.iter().map(|(l, mean)| l[j] - mean).collect()).exp())
            .collect())
    }

    pub fn normalised(&self) -> Result<Counts> {
        Ok(self.scaled(&self.size_factors()?))
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        f64::NAN
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// Benjamini and Hochberg 1995. A missing p stays missing and does not count
/// as a test.
pub fn benjamini_hochberg(p: &[Option<f64>]) -> Vec<Option<f64>> {
    let mut order: Vec<(usize, f64)> = p.iter().enumerate().filter_map(|(i, p)| p.map(|p| (i, p))).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let n = order.len() as f64;
    let mut out = vec![None; p.len()];
    let mut least = 1.0f64;
    for (rank, (i, p)) in order.iter().enumerate().rev() {
        least = least.min(p * n / (rank + 1) as f64);
        out[*i] = Some(least);
    }
    out
}

/// The derivative of the digamma function, by recurrence up to where its
/// asymptotic series is exact.
fn trigamma(mut x: f64) -> f64 {
    let mut sum = 0.0;
    while x < 12.0 {
        sum += 1.0 / (x * x);
        x += 1.0;
    }
    let r = 1.0 / (x * x);
    sum + 1.0 / x + r / 2.0 + r / x * (1.0 / 6.0 - r * (1.0 / 30.0 - r * (1.0 / 42.0 - r / 30.0)))
}

/// A gene's counts, split into the two groups by `treated`.
struct Gene<'a> {
    counts: &'a [f64],
    factors: &'a [f64],
    treated: &'a [bool],
}

const MIN_MU: f64 = 0.5;
const MIN_DISPERSION: f64 = 1e-8;
const RIDGE: f64 = 1e-6;

impl Gene<'_> {
    /// The log likelihood of a dispersion given the means, less the terms that
    /// do not involve it, with the adjustment of Cox and Reid 1987 for having
    /// fitted those means.
    fn profile(&self, mu: &[f64], log_alpha: f64) -> f64 {
        let alpha = log_alpha.exp();
        let r = 1.0 / alpha;
        let mut out = 0.0;
        let mut weights = [0.0; 2];
        for ((k, m), t) in self.counts.iter().zip(mu).zip(self.treated) {
            out += libm::lgamma(k + r) - libm::lgamma(r) - (k + r) * (m * alpha).ln_1p() + k * alpha.ln();
            weights[usize::from(*t)] += m / (1.0 + m * alpha);
        }
        out - 0.5 * (weights[0] * weights[1]).ln()
    }

    /// The dispersion that maximises the profile, drawn towards `prior` when
    /// there is one, as (log mean, variance).
    fn dispersion(&self, mu: &[f64], prior: Option<(f64, f64)>, most: f64) -> f64 {
        let score = |x: f64| self.profile(mu, x) - prior.map_or(0.0, |(m, v)| (x - m).powi(2) / (2.0 * v));
        let (low, high) = (MIN_DISPERSION.ln(), most.ln());
        // The profile can have two peaks, so a coarse scan finds the higher
        // before the search narrows on it.
        const STEPS: usize = 40;
        let step = (high - low) / STEPS as f64;
        let best = (0..=STEPS)
            .map(|i| low + step * i as f64)
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap_or(low);
        let (mut a, mut b) = ((best - step).max(low), (best + step).min(high));
        let golden = (5f64.sqrt() - 1.0) / 2.0;
        let (mut x, mut y) = (b - golden * (b - a), a + golden * (b - a));
        let (mut fx, mut fy) = (score(x), score(y));
        while b - a > 1e-8 {
            if fx > fy {
                (b, y, fy) = (y, x, fx);
                x = b - golden * (b - a);
                fx = score(x);
            } else {
                (a, x, fx) = (x, y, fy);
                y = a + golden * (b - a);
                fy = score(y);
            }
        }
        ((a + b) / 2.0).exp()
    }

    fn mean_by_group(&self) -> [f64; 2] {
        let mut sums = [(0.0, 0.0); 2];
        for ((k, s), t) in self.counts.iter().zip(self.factors).zip(self.treated) {
            let slot = &mut sums[usize::from(*t)];
            *slot = (slot.0 + k / s, slot.1 + 1.0);
        }
        sums.map(|(sum, n)| sum / n)
    }

    fn deviance(&self, mu: &[f64], alpha: f64) -> f64 {
        let r = 1.0 / alpha;
        -2.0 * self
            .counts
            .iter()
            .zip(mu)
            .map(|(k, m)| {
                libm::lgamma(k + r) - libm::lgamma(k + 1.0) - libm::lgamma(r) + k * (m * alpha).ln()
                    - (k + r) * (m * alpha).ln_1p()
            })
            .sum::<f64>()
    }

    /// The intercept and log fold change by reweighted least squares, and the
    /// standard error of the second.
    fn fit(&self, alpha: f64) -> ([f64; 2], f64) {
        let log_mean = |group: bool| {
            let logs: Vec<f64> = self
                .counts
                .iter()
                .zip(self.factors)
                .zip(self.treated)
                .filter(|(_, t)| **t == group)
                .map(|((k, s), _)| (k / s + 0.1).ln())
                .collect();
            logs.iter().sum::<f64>() / logs.len() as f64
        };
        let base = log_mean(false);
        let mut beta = [base, log_mean(true) - base];
        let means = |beta: [f64; 2]| -> Vec<f64> {
            self.factors
                .iter()
                .zip(self.treated)
                .map(|(s, t)| (s * (beta[0] + if *t { beta[1] } else { 0.0 }).exp()).max(MIN_MU))
                .collect()
        };
        let mut mu = means(beta);
        let mut before = 1000.0;
        for _ in 0..250 {
            let (mut w, mut wz) = ([0.0; 2], [0.0; 2]);
            for (i, m) in mu.iter().enumerate() {
                let weight = m / (1.0 + m * alpha);
                let z = (m / self.factors[i]).ln() + (self.counts[i] - m) / m;
                w[usize::from(self.treated[i])] += weight;
                wz[usize::from(self.treated[i])] += weight * z;
            }
            let (a, b, d) = (w[0] + w[1] + RIDGE, w[1], w[1] + RIDGE);
            let (x, y) = (wz[0] + wz[1], wz[1]);
            let det = a * d - b * b;
            beta = [((d * x - b * y) / det).clamp(-30.0, 30.0), ((a * y - b * x) / det).clamp(-30.0, 30.0)];
            mu = means(beta);
            let now = self.deviance(&mu, alpha);
            if (now - before).abs() / (now.abs() + 0.1) <= 1e-8 {
                break;
            }
            before = now;
        }
        let mut w = [0.0; 2];
        mu.iter().zip(self.treated).for_each(|(m, t)| w[usize::from(*t)] += m / (1.0 + m * alpha));
        // The last entry of H M H, where M is X'WX and H inverts M with the
        // ridge added.
        let (m0, m1) = (w[0] + w[1], w[1]);
        let (a, b, d) = (m0 + RIDGE, m1, m1 + RIDGE);
        let det = a * d - b * b;
        let h = [-b / det, a / det];
        let variance = h[0] * h[0] * m0 + 2.0 * h[0] * h[1] * m1 + h[1] * h[1] * m1;
        (beta, variance.sqrt())
    }

    /// The fold change at the peak of its posterior under a Cauchy prior of a
    /// given scale, the shrinkage of Zhu, Ibrahim and Love 2019 (apeglm).
    fn shrink(&self, alpha: f64, start: [f64; 2], scale: f64) -> f64 {
        const INTERCEPT: f64 = 15.0;
        let size = 1.0 / alpha;
        let loss = |b: [f64; 2]| {
            let mut out = b[0] * b[0] / (2.0 * INTERCEPT * INTERCEPT) + (b[1] / scale).powi(2).ln_1p();
            for ((k, s), t) in self.counts.iter().zip(self.factors).zip(self.treated) {
                let x = b[0] + if *t { b[1] } else { 0.0 };
                let e = x + (s / size).ln();
                // ln(1 + e^x), without overflow for a large x.
                let soft = if e > 0.0 { e + (-e).exp().ln_1p() } else { e.exp().ln_1p() };
                out -= k * x - (k + size) * soft;
            }
            out
        };
        // The prior can leave one peak at the estimate and one near zero.
        let settle = |mut b: [f64; 2]| {
            let mut now = loss(b);
            for _ in 0..200 {
                let spread = scale * scale + b[1] * b[1];
                let mut g = [b[0] / (INTERCEPT * INTERCEPT), 2.0 * b[1] / spread];
                let mut h = [
                    1.0 / (INTERCEPT * INTERCEPT),
                    0.0,
                    2.0 * (scale * scale - b[1] * b[1]) / (spread * spread),
                ];
                for ((k, s), t) in self.counts.iter().zip(self.factors).zip(self.treated) {
                    let x = b[0] + if *t { b[1] } else { 0.0 };
                    let p = 1.0 / (1.0 + (-(x + (s / size).ln())).exp());
                    let (slope, bend) = ((k + size) * p - k, (k + size) * p * (1.0 - p));
                    g[0] += slope;
                    h[0] += bend;
                    if *t {
                        g[1] += slope;
                        h[1] += bend;
                        h[2] += bend;
                    }
                }
                let det = h[0] * h[2] - h[1] * h[1];
                // Newton's step only goes downhill where the surface curves
                // up. Elsewhere the prior's curvature is left out.
                let (h2, det) = if h[0] > 0.0 && det > 0.0 {
                    (h[2], det)
                } else {
                    let h2 = h[1].max(1e-9) + 2.0 / spread;
                    (h2, h[0] * h2 - h[1] * h[1])
                };
                let step = [(h2 * g[0] - h[1] * g[1]) / det, (h[0] * g[1] - h[1] * g[0]) / det];
                let mut size = 1.0;
                let mut next = [b[0] - step[0], b[1] - step[1]];
                let mut then = loss(next);
                while !(then <= now) && size > 1e-10 {
                    size /= 2.0;
                    next = [b[0] - size * step[0], b[1] - size * step[1]];
                    then = loss(next);
                }
                if !(then <= now) {
                    break;
                }
                let moved = (next[0] - b[0]).abs() + (next[1] - b[1]).abs();
                (b, now) = (next, then);
                if moved < 1e-11 {
                    break;
                }
            }
            (b[1], now)
        };
        let (far, near) = (settle(start), settle([start[0] + start[1] / 2.0, 0.0]));
        if near.1 < far.1 { near.0 } else { far.0 }
    }
}

/// How dispersion falls as a gene's mean rises, a0 + a1 / mean, by the gamma
/// regression of DESeq2. Each pass sets aside the genes that are far from the
/// line of the one before. None when the genes follow no such line.
fn trend(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let mut line = (0.1, 1.0);
    for _ in 0..50 {
        let near = |(mean, d): &(f64, f64)| (1e-4..15.0).contains(&(d / (line.0 + line.1 / mean)));
        let kept: Vec<(f64, f64)> = points.iter().filter(|p| near(p)).map(|(mean, d)| (1.0 / mean, *d)).collect();
        if kept.len() < 2 {
            return None;
        }
        let mut fit = line;
        for _ in 0..200 {
            let (mut n, mut x1, mut x2, mut y0, mut y1) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for (x, d) in &kept {
                let w = 1.0 / (fit.0 + fit.1 * x).powi(2);
                n += w;
                x1 += w * x;
                x2 += w * x * x;
                y0 += w * d;
                y1 += w * x * d;
            }
            let det = n * x2 - x1 * x1;
            let next = ((x2 * y0 - x1 * y1) / det, (n * y1 - x1 * y0) / det);
            if !(next.0 > 1e-10 && next.1 > 1e-10) {
                return None;
            }
            let moved = (next.0 / fit.0).ln().abs() + (next.1 / fit.1).ln().abs();
            fit = next;
            if moved < 1e-12 {
                break;
            }
        }
        let moved = (fit.0 / line.0).ln().powi(2) + (fit.1 / line.1).ln().powi(2);
        line = fit;
        if moved < 1e-6 {
            return Some(line);
        }
    }
    None
}

/// The variance of the prior on fold changes that accounts for how far the
/// estimates spread beyond their own errors (Zhu et al. 2019, section 2.3).
fn prior_variance(folds: &[(f64, f64)]) -> f64 {
    let excess = |a: f64| {
        let (mut top, mut bottom) = (0.0, 0.0);
        for (b, se) in folds {
            let w = 1.0 / (2.0 * (a + se * se).powi(2));
            top += (b * b - se * se) * w;
            bottom += w;
        }
        top / bottom - a
    };
    let (mut low, mut high) = (1e-6f64, 400.0f64);
    if !(excess(low) > 0.0) {
        return low;
    }
    for _ in 0..200 {
        let middle = (low * high).sqrt();
        if excess(middle) > 0.0 { low = middle } else { high = middle }
    }
    low
}

/// One gene of a comparison. Fold changes are base 2, treated over control.
pub struct Outcome {
    pub base_mean: f64,
    pub fold: f64,
    pub error: f64,
    pub shrunk: f64,
    pub dispersion: f64,
    /// None for a gene with no reads at all.
    pub p: Option<f64>,
    pub adjusted: Option<f64>,
}

pub fn differential(counts: &Counts, treated: &[bool]) -> Result<Vec<Outcome>> {
    let n = treated.len();
    let sizes = [treated.iter().filter(|t| !**t).count(), treated.iter().filter(|t| **t).count()];
    if sizes[0] == 0 || sizes[1] == 0 || n < 3 {
        return Err(Error::new(
            format!("a comparison wants replicates, and the groups have {} and {} samples", sizes[0], sizes[1]),
            0,
        ));
    }
    if let Some(i) = counts.values.iter().position(|r| r.iter().any(|x| x.fract() != 0.0)) {
        return Err(Error::new(format!("'{}' has a count that is not whole", counts.genes[i]), 0)
            .hint("the test wants the raw counts, before any normalisation"));
    }
    let factors = counts.size_factors()?;
    let most = (n as f64).max(10.0);
    let live: Vec<usize> = (0..counts.genes.len()).filter(|i| counts.values[*i].iter().any(|x| *x > 0.0)).collect();
    let gene = |i: usize| Gene { counts: &counts.values[i], factors: &factors, treated };
    let base_mean = |i: usize| counts.values[i].iter().zip(&factors).map(|(k, s)| k / s).sum::<f64>() / n as f64;

    let first: Vec<(Vec<f64>, f64, f64)> = live
        .par_iter()
        .map(|i| {
            let g = gene(*i);
            let groups = g.mean_by_group();
            let mu: Vec<f64> =
                factors.iter().zip(treated).map(|(s, t)| (s * groups[usize::from(*t)]).max(MIN_MU)).collect();
            let alpha = g.dispersion(&mu, None, most);
            (mu, alpha, base_mean(*i))
        })
        .collect();

    // A dispersion that ran to its floor says nothing about the trend.
    let usable: Vec<(f64, f64)> =
        first.iter().filter(|g| g.1 >= 100.0 * MIN_DISPERSION).map(|g| (g.2, g.1)).collect();
    let line = trend(&usable);
    let flat = usable.iter().map(|g| g.1).sum::<f64>() / usable.len().max(1) as f64;
    let fitted = |mean: f64| line.map_or(flat.max(MIN_DISPERSION), |(a0, a1)| a0 + a1 / mean);
    let residuals: Vec<f64> = usable.iter().map(|(mean, d)| d.ln() - fitted(*mean).ln()).collect();
    let middle = median(residuals.clone());
    // 1.4826 turns a median absolute deviation into a standard deviation.
    let spread = (median(residuals.iter().map(|r| (r - middle).abs()).collect()) * 1.482_602_218_505_602).powi(2);
    let spread = if spread.is_finite() { spread } else { 0.0 };
    let prior = (spread - trigamma((n - 2) as f64 / 2.0)).max(0.25);

    let fits: Vec<([f64; 2], f64, f64)> = live
        .par_iter()
        .zip(&first)
        .map(|(i, (mu, alone, mean))| {
            let g = gene(*i);
            let centre = fitted(*mean).ln();
            // A gene far above the trend really is that variable, and keeps
            // its own estimate.
            let alpha = if alone.ln() > centre + 2.0 * spread.sqrt() {
                *alone
            } else {
                g.dispersion(mu, Some((centre, prior)), most)
            };
            let (beta, error) = g.fit(alpha);
            (beta, error, alpha)
        })
        .collect();

    let scale = prior_variance(&fits.iter().map(|f| (f.0[1], f.1)).collect::<Vec<_>>()).sqrt().min(1.0);
    let shrunk: Vec<f64> =
        live.par_iter().zip(&fits).map(|(i, (beta, _, alpha))| gene(*i).shrink(*alpha, *beta, scale)).collect();

    let ln2 = std::f64::consts::LN_2;
    let mut out: Vec<Outcome> = counts
        .genes
        .iter()
        .map(|_| Outcome { base_mean: 0.0, fold: 0.0, error: 0.0, shrunk: 0.0, dispersion: 0.0, p: None, adjusted: None })
        .collect();
    for (k, i) in live.iter().enumerate() {
        let (beta, error, alpha) = fits[k];
        out[*i] = Outcome {
            base_mean: first[k].2,
            fold: beta[1] / ln2,
            error: error / ln2,
            shrunk: shrunk[k] / ln2,
            dispersion: alpha,
            p: Some(libm::erfc((beta[1] / error).abs() / std::f64::consts::SQRT_2)),
            adjusted: None,
        };
    }
    let adjusted = benjamini_hochberg(&out.iter().map(|o| o.p).collect::<Vec<_>>());
    out.iter_mut().zip(adjusted).for_each(|(o, p)| o.adjusted = p);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::io::tests::Temp;
    use super::*;

    fn close(a: f64, b: f64, share: f64, what: &str) {
        assert!((a - b).abs() <= share * b.abs().max(1e-300), "{what}: {a} is not {b}");
    }

    // PyDESeq2 0.7.0, whose authors validate it against DESeq2, on the counts
    // that testdata/expression.py simulates.
    #[test]
    fn differential_expression_matches_deseq2() {
        let t = Temp::with("counts.tsv", include_str!("testdata/counts.tsv"));
        let counts = Counts::read(&t.0).unwrap();
        let factors = counts.size_factors().unwrap();
        for (got, want) in factors.iter().zip(include_str!("testdata/size_factors.tsv").lines()) {
            close(*got, want.parse().unwrap(), 1e-12, "size factor");
        }
        let treated: Vec<bool> = counts.samples.iter().map(|s| s.starts_with('b')).collect();
        let got = differential(&counts, &treated).unwrap();
        let mut checked = 0;
        for (o, line) in got.iter().zip(include_str!("testdata/deseq2.tsv").lines().skip(1)) {
            let f: Vec<&str> = line.split('\t').collect();
            if f[5].is_empty() {
                assert!(o.p.is_none() && o.adjusted.is_none(), "{line}");
                continue;
            }
            let want: Vec<f64> = f[1..9].iter().map(|x| x.parse().unwrap()).collect();
            close(o.base_mean, want[0], 1e-10, line);
            assert!((o.fold - want[1]).abs() < 1e-4, "{line}: {}", o.fold);
            close(o.error, want[2], 1e-3, line);
            assert!((o.p.unwrap() - want[4]).abs() < 1e-3 * want[4].max(1e-3), "{line}: {:?}", o.p);
            assert!((o.adjusted.unwrap() - want[5]).abs() < 2e-3 * want[5].max(1e-3), "{line}: {:?}", o.adjusted);
            close(o.dispersion, want[6], 2e-3, line);
            assert!((o.shrunk - want[7]).abs() < 2e-3, "{line}: {}", o.shrunk);
            checked += 1;
        }
        assert!(checked > 290);
    }

    // The fifteen p-values of section 3.1 of Benjamini and Hochberg 1995,
    // where the procedure rejects four at 0.05.
    #[test]
    fn false_discovery_rate_of_the_original_paper() {
        let p = [
            0.0001, 0.0004, 0.0019, 0.0095, 0.0201, 0.0278, 0.0298, 0.0344, 0.0459, 0.3240, 0.4262, 0.5719, 0.6528,
            0.7590, 1.0,
        ];
        let q = benjamini_hochberg(&p.map(Some));
        assert_eq!(q.iter().filter(|q| q.unwrap() <= 0.05).count(), 4);
        close(q[3].unwrap(), 0.0095 * 15.0 / 4.0, 1e-12, "q");
        assert_eq!(benjamini_hochberg(&[None, Some(0.5)]), [None, Some(0.5)]);
    }

    // Abramowitz and Stegun 6.4: trigamma(1) is pi^2/6 and trigamma(1/2) is
    // pi^2/2.
    #[test]
    fn trigamma_at_known_points() {
        let pi2 = std::f64::consts::PI.powi(2);
        close(trigamma(1.0), pi2 / 6.0, 1e-12, "1");
        close(trigamma(0.5), pi2 / 2.0, 1e-12, "1/2");
    }

    // By the definition in Wagner et al. 2012: the rates 10/2, 20/4 and 5/1 are
    // equal, so every gene has a third of a million.
    #[test]
    fn normalisation_by_depth_and_length() {
        let names = |s: &str| s.chars().map(|c| c.to_string()).collect::<Vec<_>>();
        let c = Counts::new(names("abc"), names("x"), vec![vec![10.0], vec![20.0], vec![5.0]]).unwrap();
        for row in &c.tpm(&[2000.0, 4000.0, 1000.0]).unwrap().values {
            close(row[0], 1e6 / 3.0, 1e-12, "tpm");
        }
        close(c.cpm().values[0][0], 10.0 / 35.0 * 1e6, 1e-12, "cpm");
        assert!(c.tpm(&[1.0]).is_err());
    }

    #[test]
    fn tables_are_read_in_every_common_layout() {
        let features = "# Program:featureCounts\nGeneid\tChr\tStart\tEnd\tStrand\tLength\ta.bam\tb.bam\n\
                        g1\tchr1\t1\t100\t+\t100\t3\t4\n";
        let t = Temp::with("features.txt", features);
        let c = Counts::read(&t.0).unwrap();
        assert_eq!((c.samples.len(), c.lengths.unwrap()[0], c.values[0][1]), (2, 100.0, 4.0));
        let t = Temp::with("r.csv", "\"s1\",\"s2\"\n\"g1\",1,2\n");
        let c = Counts::read(&t.0).unwrap();
        assert_eq!((c.samples.join(" "), c.genes[0].as_str()), ("s1 s2".to_string(), "g1"));
        let bad = |name: &str, text: &str| {
            let t = Temp::with(name, text);
            Counts::read(&t.0).err().unwrap().message
        };
        assert!(bad("b1.tsv", "g\ta\tb\nx\t1\n").contains("line 2: the header has 3 columns and this line 2"));
        assert!(bad("b2.tsv", "g\ta\nx\t-1\n").contains("'-1' is not a count"));
        assert!(bad("b3.tsv", "g\ta\nx\t1\nx\t2\n").contains("'x' names two"));
    }
}
