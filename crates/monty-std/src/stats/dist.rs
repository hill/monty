//! Distribution functions. Every cumulative function gives both tails, and
//! every quantile works from the smaller of the two.

use crate::math::special::{
    beta_tails, binomial_raw, gamma_tails, lbeta, lgamma, ln_factorial, poisson_raw,
};
use std::f64::consts::{PI, SQRT_2};

/// (P(X <= x), P(X > x))
pub type Tails = (f64, f64);

pub fn normal_pdf(z: f64) -> f64 {
    (-0.5 * z * z).exp() / (2.0 * PI).sqrt()
}

pub fn normal(z: f64) -> Tails {
    (0.5 * libm::erfc(-z / SQRT_2), 0.5 * libm::erfc(z / SQRT_2))
}

/// Wichura's algorithm AS 241, accurate to about one part in 10^16.
pub fn normal_quantile(p: f64) -> f64 {
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    let poly = |c: &[f64; 8], r: f64| c.iter().rev().fold(0.0, |acc, k| acc * r + k);
    let q = p - 0.5;
    if q.abs() <= 0.425 {
        let r = 0.180625 - q * q;
        return q
            * poly(
                &[
                    3.387132872796366608, 133.14166789178437745, 1971.5909503065514427, 13731.693765509461125,
                    45921.953931549871457, 67265.770927008700853, 33430.575583588128105, 2509.0809287301226727,
                ],
                r,
            )
            / poly(
                &[
                    1.0, 42.313330701600911252, 687.1870074920579083, 5394.1960214247511077, 21213.794301586595867,
                    39307.89580009271061, 28729.085735721942674, 5226.495278852854561,
                ],
                r,
            );
    }
    let r = (-(if q < 0.0 { p } else { 1.0 - p }).ln()).sqrt();
    let z = if r <= 5.0 {
        let r = r - 1.6;
        poly(
            &[
                1.42343711074968357734, 4.6303378461565452959, 5.7694972214606914055, 3.64784832476320460504,
                1.27045825245236838258, 0.24178072517745061177, 0.0227238449892691845833, 7.7454501427834140764e-4,
            ],
            r,
        ) / poly(
            &[
                1.0, 2.05319162663775882187, 1.6763848301838038494, 0.68976733498510000455, 0.14810397642748007459,
                0.0151986665636164571966, 5.475938084995344946e-4, 1.05075007164441684324e-9,
            ],
            r,
        )
    } else {
        let r = r - 5.0;
        poly(
            &[
                6.6579046435011037772, 5.4637849111641143699, 1.7848265399172913358, 0.29656057182850489123,
                0.026532189526576123093, 0.0012426609473880784386, 2.71155556874348757815e-5, 2.01033439929228813265e-7,
            ],
            r,
        ) / poly(
            &[
                1.0, 0.59983220655588793769, 0.13692988092273580531, 0.0148753612908506148525, 7.868691311456132591e-4,
                1.8463183175100546818e-5, 1.4215117583164458887e-7, 2.04426310338993978564e-15,
            ],
            r,
        )
    };
    z.copysign(q)
}

pub fn t_pdf(x: f64, df: f64) -> f64 {
    (-(df + 1.0) / 2.0 * (x * x / df).ln_1p() - lbeta(df / 2.0, 0.5)).exp() / df.sqrt()
}

pub fn t(x: f64, df: f64) -> Tails {
    if df.is_infinite() {
        return normal(x);
    }
    let square = x * x;
    let outside = if square.is_infinite() {
        0.0
    } else {
        beta_tails(df / 2.0, 0.5, df / (df + square), square / (df + square)).0 / 2.0
    };
    if x > 0.0 { (1.0 - outside, outside) } else { (outside, 1.0 - outside) }
}

/// The chance of a t at least this far from zero in either direction.
pub fn t_two_sided(x: f64, df: f64) -> f64 {
    2.0 * t(x.abs(), df).1
}

pub fn normal_two_sided(z: f64) -> f64 {
    2.0 * normal(z.abs()).1
}

pub fn t_quantile(p: f64, df: f64) -> f64 {
    if df.is_infinite() || p <= 0.0 || p >= 1.0 {
        return normal_quantile(p);
    }
    if p == 0.5 {
        return 0.0;
    }
    let tail = p.min(1.0 - p);
    let x = solve(f64::MAX, |x| t(x, df).1 <= tail);
    if p < 0.5 { -x } else { x }
}

pub fn chi_squared_pdf(x: f64, df: f64) -> f64 {
    gamma_pdf(x, df / 2.0, 0.5)
}

pub fn chi_squared(x: f64, df: f64) -> Tails {
    gamma_tails(df / 2.0, x / 2.0)
}

pub fn chi_squared_quantile(p: f64, df: f64) -> f64 {
    quantile(p, f64::INFINITY, |x| chi_squared(x, df))
}

pub fn f_pdf(x: f64, d1: f64, d2: f64) -> f64 {
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return if d1 < 2.0 { f64::INFINITY } else if d1 == 2.0 { 1.0 } else { 0.0 };
    }
    let ratio = d1 * x / d2;
    (d1 / 2.0 * ratio.ln() - (d1 + d2) / 2.0 * ratio.ln_1p() - lbeta(d1 / 2.0, d2 / 2.0)).exp() / x
}

pub fn f(x: f64, d1: f64, d2: f64) -> Tails {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    let total = d1 * x + d2;
    beta_tails(d1 / 2.0, d2 / 2.0, d1 * x / total, d2 / total)
}

pub fn f_quantile(p: f64, d1: f64, d2: f64) -> f64 {
    quantile(p, f64::INFINITY, |x| f(x, d1, d2))
}

pub fn beta_pdf(x: f64, a: f64, b: f64) -> f64 {
    if !(0.0..=1.0).contains(&x) {
        return 0.0;
    }
    if x == 0.0 || x == 1.0 {
        let shape = if x == 0.0 { a } else { b };
        let other = if x == 0.0 { b } else { a };
        return if shape < 1.0 { f64::INFINITY } else if shape == 1.0 { other } else { 0.0 };
    }
    ((a - 1.0) * x.ln() + (b - 1.0) * (-x).ln_1p() - lbeta(a, b)).exp()
}

pub fn beta(x: f64, a: f64, b: f64) -> Tails {
    beta_tails(a, b, x, 1.0 - x)
}

pub fn beta_quantile(p: f64, a: f64, b: f64) -> f64 {
    quantile(p, 1.0, |x| beta(x, a, b))
}

pub fn gamma_pdf(x: f64, shape: f64, rate: f64) -> f64 {
    if x < 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return if shape < 1.0 { f64::INFINITY } else if shape == 1.0 { rate } else { 0.0 };
    }
    if shape < 1.0 {
        return (shape * (rate * x).ln() - rate * x - lgamma(shape)).exp() / x;
    }
    poisson_raw(shape - 1.0, rate * x) * rate
}

pub fn gamma(x: f64, shape: f64, rate: f64) -> Tails {
    gamma_tails(shape, x * rate)
}

pub fn gamma_quantile(p: f64, shape: f64, rate: f64) -> f64 {
    quantile(p, f64::INFINITY, |x| gamma_tails(shape, x)) / rate
}

pub fn binomial_pmf(k: f64, n: f64, p: f64) -> f64 {
    if is_count(k) && k <= n { binomial_raw(k, n, p, 1.0 - p) } else { 0.0 }
}

pub fn binomial(k: f64, n: f64, p: f64) -> Tails {
    let k = k.floor();
    if k < 0.0 {
        return (0.0, 1.0);
    }
    if k >= n {
        return (1.0, 0.0);
    }
    let (upper, lower) = beta_tails(k + 1.0, n - k, p, 1.0 - p);
    (lower, upper)
}

pub fn poisson_pmf(k: f64, mean: f64) -> f64 {
    if is_count(k) { poisson_raw(k, mean) } else { 0.0 }
}

pub fn poisson(k: f64, mean: f64) -> Tails {
    if k < 0.0 {
        return (0.0, 1.0);
    }
    let (upper, lower) = gamma_tails(k.floor() + 1.0, mean);
    (lower, upper)
}

pub fn negative_binomial_pmf(k: f64, size: f64, prob: f64) -> f64 {
    if is_count(k) { size / (size + k) * binomial_raw(size, size + k, prob, 1.0 - prob) } else { 0.0 }
}

pub fn negative_binomial(k: f64, size: f64, prob: f64) -> Tails {
    if k < 0.0 { (0.0, 1.0) } else { beta_tails(size, k.floor() + 1.0, prob, 1.0 - prob) }
}

/// Drawing `draws` from `population`, of which `successes` are marked.
#[derive(Clone, Copy)]
pub struct Urn {
    pub population: f64,
    pub successes: f64,
    pub draws: f64,
}

impl Urn {
    pub fn lowest(self) -> f64 {
        (self.draws + self.successes - self.population).max(0.0)
    }

    pub fn highest(self) -> f64 {
        self.draws.min(self.successes)
    }

    pub fn pmf(self, k: f64) -> f64 {
        if !is_count(k) || k < self.lowest() || k > self.highest() {
            return 0.0;
        }
        if self.draws == 0.0 {
            return 1.0;
        }
        let failures = self.population - self.successes;
        let p = self.draws / self.population;
        let q = (self.population - self.draws) / self.population;
        binomial_raw(k, self.successes, p, q) * binomial_raw(self.draws - k, failures, p, q)
            / binomial_raw(self.draws, self.population, p, q)
    }

    /// The mass of k + 1 over the mass of k.
    fn step_up(self, k: f64) -> f64 {
        (self.successes - k) * (self.draws - k)
            / ((k + 1.0) * (self.population - self.successes - self.draws + k + 1.0))
    }

    pub fn cdf(self, k: f64) -> Tails {
        let k = k.floor();
        if k < self.lowest() {
            return (0.0, 1.0);
        }
        if k >= self.highest() {
            return (1.0, 0.0);
        }
        // Sums outwards from k on the side away from the mean, where the
        // terms only shrink.
        let mean = self.draws * self.successes / self.population;
        if k < mean {
            let (mut at, mut term) = (k, self.pmf(k));
            let mut sum = term;
            while at > self.lowest() && term > sum * 1e-17 {
                at -= 1.0;
                term /= self.step_up(at);
                sum += term;
            }
            let lower = sum.min(1.0);
            return (lower, 1.0 - lower);
        }
        let (mut at, mut term) = (k + 1.0, self.pmf(k + 1.0));
        let mut sum = term;
        while at < self.highest() && term > sum * 1e-17 {
            term *= self.step_up(at);
            at += 1.0;
            sum += term;
        }
        let upper = sum.min(1.0);
        (1.0 - upper, upper)
    }
}

fn is_count(k: f64) -> bool {
    k >= 0.0 && k.fract() == 0.0
}

/// The smallest whole number from `low` whose lower tail reaches p.
pub fn count_quantile(p: f64, low: f64, high: f64, tails: impl Fn(f64) -> Tails) -> f64 {
    if p >= 1.0 {
        return high;
    }
    // A probability that came out of the matching cdf has to give its count
    // back, so the comparison forgives the last few bits.
    let reached = |k: f64| {
        let (lower, upper) = tails(k);
        if p <= 0.5 { lower >= p * (1.0 - 1e-14) } else { upper <= 1.0 - p + 4.0 * f64::EPSILON }
    };
    if reached(low) {
        return low;
    }
    let mut below = low;
    let mut width = 1.0;
    let mut above = low + width;
    while above < high && !reached(above) {
        below = above;
        width *= 2.0;
        above = low + width;
    }
    above = above.min(high);
    while above - below > 1.0 {
        let middle = ((above + below) / 2.0).floor();
        if reached(middle) { above = middle } else { below = middle }
    }
    above
}

/// The quantile of a distribution on (0, top).
fn quantile(p: f64, top: f64, tails: impl Fn(f64) -> Tails) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return top;
    }
    let top = top.min(f64::MAX);
    if p <= 0.5 { solve(top, |x| tails(x).0 >= p) } else { solve(top, |x| tails(x).1 <= 1.0 - p) }
}

/// The smallest positive number where a test that stays true turns true.
/// Halving the bit pattern walks every scale from 1e-300 to 1e300 in the same
/// 63 steps and ends on the exact neighbouring number.
pub fn solve(top: f64, reached: impl Fn(f64) -> bool) -> f64 {
    let (mut below, mut above) = (0u64, top.to_bits());
    while above - below > 1 {
        let middle = below + (above - below) / 2;
        if reached(f64::from_bits(middle)) { above = middle } else { below = middle }
    }
    f64::from_bits(above)
}

/// The non-central chi-squared lower tail.
pub fn noncentral_chi_squared(x: f64, df: f64, shift: f64) -> f64 {
    poisson_mixture(shift / 2.0, |j| gamma_tails(df / 2.0 + j, x / 2.0).0)
}

/// The non-central F lower tail.
pub fn noncentral_f(x: f64, d1: f64, d2: f64, shift: f64) -> f64 {
    let total = d1 * x + d2;
    poisson_mixture(shift / 2.0, |j| beta_tails(d1 / 2.0 + j, d2 / 2.0, d1 * x / total, d2 / total).0)
}

/// Sums outwards from the likeliest term.
fn poisson_mixture(mean: f64, part: impl Fn(f64) -> f64) -> f64 {
    let mode = mean.floor();
    let mut sum = 0.0;
    let mut j = mode;
    loop {
        let weight = poisson_raw(j, mean);
        sum += weight * part(j);
        if weight < 1e-17 {
            break;
        }
        j += 1.0;
    }
    j = mode;
    while j > 0.0 {
        j -= 1.0;
        let weight = poisson_raw(j, mean);
        sum += weight * part(j);
        if weight < 1e-17 {
            break;
        }
    }
    sum.min(1.0)
}

/// The interval of shifts under which an observed statistic is unsurprising,
/// from its lower tail as a function of the shift.
pub fn shift_interval(level: f64, lower_tail: impl Fn(f64) -> f64) -> (f64, f64) {
    let alpha = 1.0 - level;
    let find = |target: f64| {
        if lower_tail(0.0) <= target {
            return 0.0;
        }
        let mut high = 1.0;
        while lower_tail(high) > target && high < 1e8 {
            high *= 2.0;
        }
        let mut low = 0.0;
        for _ in 0..60 {
            let middle = (low + high) / 2.0;
            if lower_tail(middle) > target { low = middle } else { high = middle }
        }
        (low + high) / 2.0
    };
    (find(1.0 - alpha / 2.0), find(alpha / 2.0))
}

/// Sixteen-point Gauss-Legendre nodes and weights, the positive half.
const GAUSS: [(f64, f64); 8] = [
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_5),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_4, 0.169_156_519_395_002_54),
    (0.617_876_244_402_643_7, 0.149_595_988_816_576_73),
    (0.755_404_408_355_003, 0.124_628_971_255_533_87),
    (0.865_631_202_387_831_7, 0.095_158_511_682_492_78),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_89),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_096),
];

fn integrate(a: f64, b: f64, panels: usize, f: impl Fn(f64) -> f64) -> f64 {
    let half = (b - a) / panels as f64 / 2.0;
    let mut sum = 0.0;
    for i in 0..panels {
        let centre = a + (2 * i + 1) as f64 * half;
        for (node, weight) in GAUSS {
            sum += weight * (f(centre - node * half) + f(centre + node * half));
        }
    }
    sum * half
}

/// The chance that the range of `groups` standard normals exceeds w.
fn normal_range_upper(w: f64, groups: f64) -> f64 {
    if w <= 0.0 {
        return 1.0;
    }
    // With z the largest of the group, 1 - (1 - below)^(k-1) is the chance
    // that some other value falls more than w beneath it.
    let upper = integrate(-8.5, 8.5, 10, |z| {
        let largest = normal(z).0;
        let below = normal(z - w).0;
        let others = groups - 1.0;
        normal_pdf(z) * (largest.powf(others) - (largest - below).max(0.0).powf(others))
    });
    (groups * upper).clamp(0.0, 1.0)
}

/// The upper tail of the studentised range, which Tukey's comparisons use.
pub fn studentised_range_upper(q: f64, groups: f64, df: f64) -> f64 {
    if q <= 0.0 {
        return 1.0;
    }
    if df > 1e5 {
        return normal_range_upper(q, groups);
    }
    // Integrates over the log of s, the ratio of the estimated spread to the
    // true one, because a large q draws all its mass from an s near zero.
    let low = (chi_squared_quantile(1e-17, df) / df).ln() / 2.0;
    let high = (solve(f64::MAX, |x| chi_squared(x, df).1 <= 1e-17) / df).ln() / 2.0;
    let log_norm = ln_spread_constant(df);
    let upper = integrate(low, high, 16, |t| {
        let s = t.exp();
        (log_norm + df * t - df * s * s / 2.0).exp() * normal_range_upper(q * s, groups)
    });
    upper.clamp(0.0, 1.0)
}

/// The log of the constant in the density of ln(s).
fn ln_spread_constant(df: f64) -> f64 {
    std::f64::consts::LN_2 + df / 2.0 * (df / 2.0).ln() - lgamma(df / 2.0)
}

/// The studentised range that is exceeded with chance alpha.
pub fn studentised_range_critical(alpha: f64, groups: f64, df: f64) -> f64 {
    let mut high = 4.0;
    while studentised_range_upper(high, groups, df) > alpha {
        high *= 2.0;
    }
    let mut low = 0.0;
    for _ in 0..40 {
        let middle = (low + high) / 2.0;
        if studentised_range_upper(middle, groups, df) > alpha { low = middle } else { high = middle }
    }
    (low + high) / 2.0
}

/// ln P(X = k) for a Poisson count, for likelihoods.
pub fn poisson_ln_pmf(k: f64, mean: f64) -> f64 {
    if mean == 0.0 { if k == 0.0 { 0.0 } else { f64::NEG_INFINITY } } else { k * mean.ln() - mean - ln_factorial(k) }
}
