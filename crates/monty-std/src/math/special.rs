//! Special functions behind the `math` and `stats` packages.
//!
//! The incomplete gamma and beta functions return both tails, because
//! `1 - p` throws away every digit of the small p-values a genome-wide scan
//! lives on.
//!
//! Three methods share the work, and each takes a bounded number of steps.
//! Series and continued fractions serve ordinary shapes. Past `LARGE` they
//! need too many terms, so the tail is integrated along the density. Past
//! `HUGE` a normal curve with a correction is exact to the last digit an f64
//! can use. A fraction that did not settle gives NaN, which callers turn into
//! an error.

use std::f64::consts::{LN_2, PI, SQRT_2};

const LN_SQRT_2PI: f64 = 0.918_938_533_204_672_7;
const EPS: f64 = 1e-16;
const LARGE: f64 = 1e5;
const HUGE: f64 = 1e8;
/// Shapes up to `LARGE` settle in a few multiples of its square root.
const STEPS: usize = 20_000;

pub fn lgamma(x: f64) -> f64 {
    libm::lgamma(x)
}

pub fn lbeta(a: f64, b: f64) -> f64 {
    let (small, big) = if a < b { (a, b) } else { (b, a) };
    if big < 100.0 {
        return lgamma(a) + lgamma(b) - lgamma(a + b);
    }
    // Stirling's formula by hand, because lgamma(big) and lgamma(big + small)
    // agree in every digit when big is large enough.
    let n = small + big;
    lgamma(small) + small - small * n.ln() - (big - 0.5) * (small / big).ln_1p() + stirling_error(big)
        - stirling_error(n)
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
            None => return (-(n + 1.0).ln() - lbeta(n - k + 1.0, k + 1.0)).exp(),
        }
        i += 1.0;
    }
    exact as f64
}

/// The error of Stirling's formula, ln(n!) - ln(sqrt(2 pi n) (n/e)^n).
pub fn stirling_error(n: f64) -> f64 {
    if n <= 15.0 {
        return lgamma(n + 1.0) - (n + 0.5) * n.ln() + n - LN_SQRT_2PI;
    }
    let nn = n * n;
    (1.0 / 12.0 - (1.0 / 360.0 - (1.0 / 1260.0 - (1.0 / 1680.0 - 1.0 / 1188.0 / nn) / nn) / nn) / nn) / n
}

/// x ln(x/np) + np - x, without the cancellation when x is close to np.
pub fn deviance_part(x: f64, np: f64) -> f64 {
    deviance_over(x, np, x - np)
}

/// `deviance_part` for a caller that knows x - np better than the two rounded
/// numbers tell it.
fn deviance_over(x: f64, np: f64, gap: f64) -> f64 {
    if x.max(np) > 1e300 {
        // Shrinks all three so that x + np fits.
        return deviance_over(x / 1024.0, np / 1024.0, gap / 1024.0) * 1024.0;
    }
    if gap.abs() < 0.1 * (x + np) {
        let v = gap / (x + np);
        let mut s = gap * v;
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

/// The binomial mass at x hits and `rest` misses, for real numbers of each.
/// `q` is passed beside `p`, and `rest` in place of a total, so that none is
/// rounded away when it is tiny.
pub fn binomial_raw(x: f64, rest: f64, p: f64, q: f64) -> f64 {
    if p == 0.0 {
        return if x == 0.0 { 1.0 } else { 0.0 };
    }
    if q == 0.0 {
        return if rest == 0.0 { 1.0 } else { 0.0 };
    }
    if x < 0.0 || rest < 0.0 {
        return 0.0;
    }
    let n = x + rest;
    if x == 0.0 {
        return if n == 0.0 { 1.0 } else { (n * if p < 0.1 { (-p).ln_1p() } else { q.ln() }).exp() };
    }
    if rest == 0.0 {
        return (n * if q < 0.1 { (-q).ln_1p() } else { p.ln() }).exp();
    }
    let c = stirling_error(n) - stirling_error(x) - stirling_error(rest)
        - deviance_part(x, n * p)
        - deviance_part(rest, n * q);
    c.exp() * (n / x / rest / (2.0 * PI)).sqrt()
}

/// x^a y^b / B(a, b), which is the beta density on the scale of ln(x / y).
pub fn beta_front(a: f64, b: f64, x: f64, y: f64) -> f64 {
    let n = a + b;
    binomial_raw(a, b, x, y) * (a.max(b) / n) * a.min(b)
}

/// The regularised incomplete gamma function, as (P(a, x), Q(a, x)).
pub fn gamma_tails(a: f64, x: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    if a > HUGE {
        return near_normal(deviance_part(a, x), (x - a) / a.sqrt(), 1.0 / a.sqrt());
    }
    let front = poisson_raw(a, x);
    if front == 0.0 {
        return if x < a { (0.0, 1.0) } else { (1.0, 0.0) };
    }
    if a > LARGE {
        let side = if x < a { -1.0 } else { 1.0 };
        let fall = |t: f64| x * (side * t).exp_m1() - a * side * t;
        let tail = (a * front * beyond(side * (x - a), x, fall)).min(1.0);
        return if x < a { (tail, 1.0 - tail) } else { (1.0 - tail, tail) };
    }
    if x < a + 1.0 {
        let (mut sum, mut term, mut k) = (1.0, 1.0, a);
        for _ in 0..STEPS {
            k += 1.0;
            term *= x / k;
            sum += term;
            if term < sum * EPS {
                let p = (front * sum).min(1.0);
                return (p, 1.0 - p);
            }
        }
        return (f64::NAN, f64::NAN);
    }
    let mut b = x + 1.0 - a;
    let mut c = 1.0 / f64::MIN_POSITIVE;
    let mut d = 1.0 / b;
    let mut h = d;
    for i in 1..STEPS {
        let i = i as f64;
        let an = -i * (i - a);
        b += 2.0;
        d = 1.0 / floor_away(an * d + b);
        c = floor_away(b + an / c);
        let step = d * c;
        h *= step;
        if (step - 1.0).abs() < EPS * 4.0 {
            let q = (front * a * h).clamp(0.0, 1.0);
            return (1.0 - q, q);
        }
    }
    (f64::NAN, f64::NAN)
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
    let least = a.min(b);
    if least > HUGE {
        return beta_near_normal(a, b, x, y);
    }
    let n = a + b;
    if a.max(b) <= LARGE {
        if x > (a + 1.0) / (n + 2.0) {
            let (upper, lower) = beta_fraction(b, a, y, x);
            return (lower, upper);
        }
        return beta_fraction(a, b, x, y);
    }
    // With one shape small the density has a long tail on that shape's side,
    // which the fraction handles and an integral does not.
    if least < 1000.0 {
        if a <= b && x * n <= a + 1.0 {
            return beta_fraction(a, b, x, y);
        }
        if b < a && y * n <= b + 1.0 {
            let (upper, lower) = beta_fraction(b, a, y, x);
            return (lower, upper);
        }
    }
    let slope = if a < b { n * x - a } else { b - n * y };
    let side = if slope < 0.0 { -1.0 } else { 1.0 };
    let front = beta_front(a, b, x, y);
    let tail = if front == 0.0 {
        0.0
    } else {
        let fall = |t: f64| {
            a * (y * (-side * t).exp_m1()).ln_1p() + b * (x * (side * t).exp_m1()).ln_1p()
        };
        (front * beyond(slope.abs(), a.max(b) * x * y, fall)).min(1.0)
    };
    if side < 0.0 { (tail, 1.0 - tail) } else { (1.0 - tail, tail) }
}

fn beta_fraction(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    let front = beta_front(a, b, x, y) / a;
    if front == 0.0 {
        return (0.0, 1.0);
    }
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 / floor_away(1.0 - qab * x / qap);
    let mut h = d;
    for m in 1..STEPS {
        let m = m as f64;
        let m2 = 2.0 * m;
        let even = m * ((b - m) * x) / ((qam + m2) * (a + m2));
        d = 1.0 / floor_away(1.0 + even * d);
        c = floor_away(1.0 + even / c);
        h *= d * c;
        let odd = -(a + m) * ((qab + m) * x) / ((a + m2) * (qap + m2));
        d = 1.0 / floor_away(1.0 + odd * d);
        c = floor_away(1.0 + odd / c);
        let step = d * c;
        h *= step;
        if (step - 1.0).abs() < EPS * 4.0 {
            let p = (front * h).clamp(0.0, 1.0);
            return (p, 1.0 - p);
        }
    }
    (f64::NAN, f64::NAN)
}

/// The integral of exp(-fall(t)) over t above 0, for a convex `fall` that
/// starts at 0 with the given slope and curvature.
pub fn beyond(slope: f64, curvature: f64, fall: impl Fn(f64) -> f64) -> f64 {
    // exp(-40) is beneath the last digit of the sum.
    const GONE: f64 = 40.0;
    let mut end = (GONE / slope.max(0.0)).min((2.0 * GONE / curvature).sqrt());
    let mut near = 0.0;
    for _ in 0..200 {
        if fall(end) >= GONE {
            break;
        }
        near = end;
        end *= 2.0;
    }
    for _ in 0..6 {
        let middle = near + (end - near) / 2.0;
        if fall(middle) >= GONE { end = middle } else { near = middle }
    }
    integrate(0.0, end, 6, |t| (-fall(t)).exp())
}

/// Lugannani and Rice's formula for both tails. `deviance` is the log of how
/// far the density has fallen from its peak, `z` the distance from the mean in
/// standard deviations, and `half_skew` half the skewness.
fn near_normal(deviance: f64, z: f64, half_skew: f64) -> (f64, f64) {
    let root = (2.0 * deviance).sqrt().copysign(z);
    // The two reciprocals agree to all their digits near the mean, where their
    // difference tends to a third of half the skewness.
    let bend = if z.abs() < 1e-3 { half_skew / 3.0 } else { 1.0 / root - 1.0 / z };
    let shift = (-deviance).exp() / (2.0 * PI).sqrt() * bend;
    let lower = 0.5 * libm::erfc(-root / SQRT_2) + shift;
    let upper = 0.5 * libm::erfc(root / SQRT_2) - shift;
    (lower.clamp(0.0, 1.0), upper.clamp(0.0, 1.0))
}

fn beta_near_normal(a: f64, b: f64, x: f64, y: f64) -> (f64, f64) {
    if a.max(b) > 1e300 {
        // The sum of the shapes could overflow. Dividing both by 1024 divides
        // the deviance by 1024 and the gap by its root, and multiplies the skew
        // by that root.
        let (deviance, z, half_skew) = beta_place(a / 1024.0, b / 1024.0, x, y);
        return near_normal(1024.0 * deviance, 32.0 * z, half_skew / 32.0);
    }
    let (deviance, z, half_skew) = beta_place(a, b, x, y);
    near_normal(deviance, z, half_skew)
}

/// What `near_normal` needs to know of a point of a beta distribution. The gap
/// to the mean is worked out once, from the smaller of x and y, because the
/// formula subtracts two terms that both depend on it.
fn beta_place(a: f64, b: f64, x: f64, y: f64) -> (f64, f64, f64) {
    let n = a + b;
    let gap = if a < b { n.mul_add(x, -a) } else { -n.mul_add(y, -b) };
    let deviance = deviance_over(a, n * x, -gap) + deviance_over(b, n * y, gap);
    let spread = a.min(b).sqrt() * (a.max(b) / n).sqrt();
    (deviance, gap / spread, (b - a) / n / spread)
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

pub fn integrate(a: f64, b: f64, panels: usize, f: impl Fn(f64) -> f64) -> f64 {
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

/// ln(n!) for whole n.
pub fn ln_factorial(n: f64) -> f64 {
    if n < 2.0 { 0.0 } else { lgamma(n + 1.0) }
}

/// ln(1 + e^x) without overflow.
pub fn softplus(x: f64) -> f64 {
    if x > 0.0 { x + (-x).exp().ln_1p() } else if x == 0.0 { LN_2 } else { x.exp().ln_1p() }
}
