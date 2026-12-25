//! Special functions behind the `math` and `stats` packages.
//!
//! The incomplete gamma and beta functions return both tails, because
//! `1 - p` throws away every digit of the small p-values a genome-wide scan
//! lives on.

use std::f64::consts::{LN_2, PI};

const LN_SQRT_2PI: f64 = 0.918_938_533_204_672_7;
const EPS: f64 = 1e-16;

pub fn lgamma(x: f64) -> f64 {
    libm::lgamma(x)
}

pub fn lbeta(a: f64, b: f64) -> f64 {
    lgamma(a) + lgamma(b) - lgamma(a + b)
}

/// The derivative of `lgamma`, for x above zero.
pub fn digamma(mut x: f64) -> f64 {
    let mut shift = 0.0;
    while x < 10.0 {
        shift -= 1.0 / x;
        x += 1.0;
    }
    let f = 1.0 / (x * x);
    let series = f
        * (1.0 / 12.0
            - f * (1.0 / 120.0 - f * (1.0 / 252.0 - f * (1.0 / 240.0 - f * (1.0 / 132.0 - f * 691.0 / 32760.0)))));
    shift + x.ln() - 0.5 / x - series
}

/// The second derivative of `lgamma`, for x above zero.
pub fn trigamma(mut x: f64) -> f64 {
    let mut shift = 0.0;
    while x < 10.0 {
        shift += 1.0 / (x * x);
        x += 1.0;
    }
    let f = 1.0 / (x * x);
    let series = f
        * (1.0 / 6.0 - f * (1.0 / 30.0 - f * (1.0 / 42.0 - f * (1.0 / 30.0 - f * (5.0 / 66.0 - f * 691.0 / 2730.0)))));
    shift + 1.0 / x + f / 2.0 + series / x
}

/// The inverse of erf on (-1, 1). Giles's approximation gives the start and
/// Halley steps finish it, on erfc near the ends where erf has run out of
/// digits.
pub fn erfinv(x: f64) -> f64 {
    if x == 0.0 {
        return 0.0;
    }
    let y = x.abs();
    let w = -((1.0 - y) * (1.0 + y)).ln();
    let poly = |c: &[f64], w: f64| c.iter().fold(0.0, |acc, k| acc * w + k);
    let mut r = if w < 5.0 {
        poly(
            &[
                2.81022636e-08, 3.43273939e-07, -3.5233877e-06, -4.39150654e-06, 0.00021858087, -0.00125372503,
                -0.00417768164, 0.246640727, 1.50140941,
            ],
            w - 2.5,
        ) * y
    } else {
        poly(
            &[
                -0.000200214257, 0.000100950558, 0.00134934322, -0.00367342844, 0.00573950773, -0.0076224613,
                0.00943887047, 1.00167406, 2.83297682,
            ],
            w.sqrt() - 3.0,
        ) * y
    };
    for _ in 0..3 {
        let err = if y < 0.5 { libm::erf(r) - y } else { (1.0 - y) - libm::erfc(r) };
        let slope = 2.0 / PI.sqrt() * (-r * r).exp();
        r -= err / (slope + r * err);
    }
    r.copysign(x)
}

/// n choose k. Exact while the answer is a whole number an f64 can hold.
pub fn comb(n: f64, k: f64) -> f64 {
    if k > n {
        return 0.0;
    }
    let k = k.min(n - k);
    let mut exact: u128 = 1;
    let mut i = 1.0;
    while i <= k {
        match exact.checked_mul((n - k + i) as u128) {
            Some(product) => exact = product / i as u128,
            None => return (lgamma(n + 1.0) - lgamma(k + 1.0) - lgamma(n - k + 1.0)).exp(),
        }
        i += 1.0;
    }
    exact as f64
}

/// The error of Stirling's formula, ln(n!) - ln(sqrt(2 pi n) (n/e)^n).
fn stirling_error(n: f64) -> f64 {
    if n <= 15.0 {
        return lgamma(n + 1.0) - (n + 0.5) * n.ln() + n - LN_SQRT_2PI;
    }
    let nn = n * n;
    (1.0 / 12.0 - (1.0 / 360.0 - (1.0 / 1260.0 - (1.0 / 1680.0 - 1.0 / 1188.0 / nn) / nn) / nn) / nn) / n
}

/// x ln(x/np) + np - x, without the cancellation when x is close to np.
fn deviance_part(x: f64, np: f64) -> f64 {
    if (x - np).abs() < 0.1 * (x + np) {
        let v = (x - np) / (x + np);
        let mut s = (x - np) * v;
        let mut ej = 2.0 * x * v;
        for j in 1..1000 {
            ej *= v * v;
            let next = s + ej / (2 * j + 1) as f64;
            if next == s {
                return next;
            }
            s = next;
        }
    }
    x * (x / np).ln() + np - x
}

/// The Poisson mass at x, for any real x of zero or more. Loader's saddle
/// point form, which keeps its digits where `exp(x ln m - m - lgamma)` loses
/// them.
pub fn poisson_raw(x: f64, mean: f64) -> f64 {
    if mean == 0.0 {
        return if x == 0.0 { 1.0 } else { 0.0 };
    }
    if x == 0.0 {
        return (-mean).exp();
    }
    if x < 1e-290 {
        return (-mean + x * mean.ln() - lgamma(x + 1.0)).exp();
    }
    (-stirling_error(x) - deviance_part(x, mean)).exp() / (2.0 * PI * x).sqrt()
}

/// The binomial mass at x of n for real x and n. `q` is passed beside `p` so
/// that neither is rounded when it is tiny.
pub fn binomial_raw(x: f64, n: f64, p: f64, q: f64) -> f64 {
    if p == 0.0 {
        return if x == 0.0 { 1.0 } else { 0.0 };
    }
    if q == 0.0 {
        return if x == n { 1.0 } else { 0.0 };
    }
    if x == 0.0 {
        return if n == 0.0 { 1.0 } else { (n * if p < 0.1 { (-p).ln_1p() } else { q.ln() }).exp() };
    }
    if x == n {
        return (n * if q < 0.1 { (-q).ln_1p() } else { p.ln() }).exp();
    }
    if x < 0.0 || x > n {
        return 0.0;
    }
    let c = stirling_error(n) - stirling_error(x) - stirling_error(n - x)
        - deviance_part(x, n * p)
        - deviance_part(n - x, n * q);
    c.exp() * (n / (2.0 * PI * x * (n - x))).sqrt()
}

/// The regularised incomplete gamma function, as (P(a, x), Q(a, x)).
pub fn gamma_tails(a: f64, x: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    let front = poisson_raw(a, x);
    if x < a + 1.0 {
        let (mut sum, mut term, mut k) = (1.0, 1.0, a);
        loop {
            k += 1.0;
            term *= x / k;
            sum += term;
            if term < sum * EPS {
                break;
            }
        }
        let p = (front * sum).min(1.0);
        return (p, 1.0 - p);
    }
    let mut b = x + 1.0 - a;
    let mut c = 1.0 / f64::MIN_POSITIVE;
    let mut d = 1.0 / b;
    let mut h = d;
    let mut i = 1.0;
    // The fraction settles in a few multiples of sqrt(a) steps.
    let limit = 1000.0 + 50.0 * a.sqrt();
    while i < limit {
        let an = -i * (i - a);
        b += 2.0;
        d = 1.0 / floor_away(an * d + b);
        c = floor_away(b + an / c);
        let step = d * c;
        h *= step;
        if (step - 1.0).abs() < EPS * 4.0 {
            break;
        }
        i += 1.0;
    }
    let q = (front * a * h).clamp(0.0, 1.0);
    (1.0 - q, q)
}

/// Lentz's method divides by these, so an exact zero is nudged off zero.
fn floor_away(x: f64) -> f64 {
    if x.abs() < 1e-300 { 1e-300 } else { x }
}

/// The regularised incomplete beta function, as (I_x(a, b), 1 - I_x(a, b)).
/// `y` is 1 - x, passed separately for the same reason `binomial_raw` takes
/// both.
pub fn beta_tails(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if y <= 0.0 {
        return (1.0, 0.0);
    }
    if x > (a + 1.0) / (a + b + 2.0) {
        let (upper, lower) = beta_fraction(b, a, y, x);
        return (lower, upper);
    }
    beta_fraction(a, b, x, y)
}

fn beta_fraction(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    let front = binomial_raw(a, a + b, x, y) * b / (a + b);
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 / floor_away(1.0 - qab * x / qap);
    let mut h = d;
    let limit = 1000.0 + 50.0 * a.max(b).sqrt();
    let mut m = 1.0;
    while m < limit {
        let m2 = 2.0 * m;
        let even = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 / floor_away(1.0 + even * d);
        c = floor_away(1.0 + even / c);
        h *= d * c;
        let odd = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 / floor_away(1.0 + odd * d);
        c = floor_away(1.0 + odd / c);
        let step = d * c;
        h *= step;
        if (step - 1.0).abs() < EPS * 4.0 {
            break;
        }
        m += 1.0;
    }
    let p = (front * h).clamp(0.0, 1.0);
    (p, 1.0 - p)
}

/// ln(n!) for whole n.
pub fn ln_factorial(n: f64) -> f64 {
    if n < 2.0 { 0.0 } else { lgamma(n + 1.0) }
}

/// ln(1 + e^x) without overflow.
pub fn softplus(x: f64) -> f64 {
    if x > 0.0 { x + (-x).exp().ln_1p() } else if x == 0.0 { LN_2 } else { x.exp().ln_1p() }
}
