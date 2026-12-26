//! Kinds of distribution whose density is known, with its slopes. A prior and
//! a likelihood are made of these.

use crate::math::special::{digamma, lbeta, lgamma};
use crate::stats::dist::normal_quantile;
use crate::stats::fail;
use monty_vm::native::NativeFn;
use monty_vm::trace::BinOp::{self, Ge, Gt, Le};
use monty_vm::trace::Law;
use monty_vm::value::{DistSamples, Family, Sampler};
use monty_vm::{Error, Result, Value};
use std::f64::consts::PI;

pub type Kind = &'static dyn Family;

type Random<'a> = &'a mut dyn FnMut() -> f64;

/// Everything a family is, as plain functions.
struct Known {
    name: &'static str,
    params: &'static [&'static str],
    checks: &'static [(usize, BinOp, f64)],
    draw: fn(&[f64], Random) -> f64,
    density: fn(f64, &[f64]) -> f64,
    /// Along x, then along each parameter.
    slopes: fn(f64, &[f64], &mut [f64]),
    support: fn(&[f64]) -> (f64, f64),
    counts: bool,
}

impl Family for Known {
    fn name(&self) -> &'static str {
        self.name
    }
    fn params(&self) -> &'static [&'static str] {
        self.params
    }
    fn checks(&self) -> &'static [(usize, BinOp, f64)] {
        self.checks
    }
    fn draw(&self, p: &[f64], random: &mut dyn FnMut() -> f64) -> f64 {
        (self.draw)(p, random)
    }
    fn log_density(&self, x: f64, p: &[f64]) -> f64 {
        let (low, high) = (self.support)(p);
        if !(low <= x && x <= high) || (self.counts && x.fract() != 0.0) {
            return f64::NEG_INFINITY;
        }
        (self.density)(x, p)
    }
    fn slopes(&self, x: f64, p: &[f64], out: &mut [f64]) {
        (self.slopes)(x, p, out);
    }
    fn support(&self, p: &[f64]) -> (f64, f64) {
        (self.support)(p)
    }
    fn counts(&self) -> bool {
        self.counts
    }
}

const INF: f64 = f64::INFINITY;
/// Half the log of twice pi.
const HALF_LOG_TAU: f64 = 0.918_938_533_204_672_8;

fn open(random: Random) -> f64 {
    random().max(f64::EPSILON / 4.0)
}

fn standard(random: Random) -> f64 {
    normal_quantile(open(random))
}

/// Marsaglia and Tsang's method.
fn gamma_draw(shape: f64, random: Random) -> f64 {
    if shape < 1.0 {
        let boost = open(random).powf(1.0 / shape);
        return gamma_draw(shape + 1.0, random) * boost;
    }
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let z = standard(random);
        let v = (1.0 + c * z).powi(3);
        if v > 0.0 && open(random).ln() < 0.5 * z * z + d - d * v + d * v.ln() {
            return d * v;
        }
    }
}

/// Large means are halved by a gamma draw, as Ahrens and Dieter do, until
/// counting is quick.
fn poisson_draw(mut mean: f64, random: Random) -> f64 {
    let mut count = 0.0;
    while mean > 30.0 {
        let m = (mean * 0.875).floor();
        let x = gamma_draw(m, random);
        if x >= mean {
            return count + binomial_draw(m - 1.0, mean / x, random);
        }
        count += m;
        mean -= x;
    }
    let (floor, mut product) = ((-mean).exp(), random());
    while product > floor {
        count += 1.0;
        product *= random();
    }
    count
}

fn binomial_draw(mut n: f64, mut p: f64, random: Random) -> f64 {
    let mut count = 0.0;
    // The median of n uniforms is a beta draw, which splits the job in half.
    while n > 40.0 {
        let a = 1.0 + (n / 2.0).floor();
        let b = n + 1.0 - a;
        let (x, y) = (gamma_draw(a, random), gamma_draw(b, random));
        let mid = x / (x + y);
        if mid >= p {
            n = a - 1.0;
            p /= mid;
        } else {
            count += a;
            n = b - 1.0;
            p = (p - mid) / (1.0 - mid);
        }
    }
    (0..n as usize).for_each(|_| count += f64::from(random() < p));
    count
}

/// `k ln p`, which is nothing for no events however unlikely they are.
fn times_log(k: f64, p: f64) -> f64 {
    if k == 0.0 { 0.0 } else { k * p.ln() }
}

fn over(k: f64, p: f64) -> f64 {
    if k == 0.0 { 0.0 } else { k / p }
}

static GAUSS: Known = Known {
    name: "gauss",
    params: &["mu", "sigma"],
    checks: &[(1, Gt, 0.0)],
    draw: |p, r| p[0] + p[1] * standard(r),
    density: |x, p| {
        let z = (x - p[0]) / p[1];
        -0.5 * z * z - p[1].ln() - HALF_LOG_TAU
    },
    slopes: |x, p, out| {
        let z = (x - p[0]) / p[1];
        (out[0], out[1], out[2]) = (-z / p[1], z / p[1], (z * z - 1.0) / p[1]);
    },
    support: |_| (-INF, INF),
    counts: false,
};

static UNIFORM: Known = Known {
    name: "uniform",
    params: &["low", "high"],
    checks: &[],
    draw: |p, r| p[0] + (p[1] - p[0]) * r(),
    density: |_, p| -(p[1] - p[0]).ln(),
    slopes: |_, p, out| {
        let w = 1.0 / (p[1] - p[0]);
        (out[0], out[1], out[2]) = (0.0, w, -w);
    },
    support: |p| (p[0], p[1]),
    counts: false,
};

static LOG_NORMAL: Known = Known {
    name: "log_normal",
    params: &["mu", "sigma"],
    checks: &[(1, Gt, 0.0)],
    draw: |p, r| (p[0] + p[1] * standard(r)).exp(),
    density: |x, p| {
        if x <= 0.0 {
            return -INF;
        }
        let z = (x.ln() - p[0]) / p[1];
        -0.5 * z * z - p[1].ln() - x.ln() - HALF_LOG_TAU
    },
    slopes: |x, p, out| {
        let z = (x.ln() - p[0]) / p[1];
        (out[0], out[1], out[2]) = (-(z / p[1] + 1.0) / x, z / p[1], (z * z - 1.0) / p[1]);
    },
    support: |_| (0.0, INF),
    counts: false,
};

static BERNOULLI: Known = Known {
    name: "bernoulli",
    params: &["p"],
    checks: &[(0, Ge, 0.0), (0, Le, 1.0)],
    draw: |p, r| f64::from(r() < p[0]),
    density: |x, p| times_log(x, p[0]) + times_log(1.0 - x, 1.0 - p[0]),
    slopes: |x, p, out| (out[0], out[1]) = (0.0, over(x, p[0]) - over(1.0 - x, 1.0 - p[0])),
    support: |_| (0.0, 1.0),
    counts: true,
};

static HALF_NORMAL: Known = Known {
    name: "half_normal",
    params: &["sigma"],
    checks: &[(0, Gt, 0.0)],
    draw: |p, r| (p[0] * standard(r)).abs(),
    density: |x, p| 2f64.ln() - 0.5 * (x / p[0]).powi(2) - p[0].ln() - HALF_LOG_TAU,
    slopes: |x, p, out| {
        let z = x / p[0];
        (out[0], out[1]) = (-z / p[0], (z * z - 1.0) / p[0]);
    },
    support: |_| (0.0, INF),
    counts: false,
};

static HALF_CAUCHY: Known = Known {
    name: "half_cauchy",
    params: &["scale"],
    checks: &[(0, Gt, 0.0)],
    draw: |p, r| p[0] * (0.5 * PI * r()).tan(),
    density: |x, p| (2.0 / (PI * p[0])).ln() - (x / p[0]).powi(2).ln_1p(),
    slopes: |x, p, out| {
        let square = p[0] * p[0] + x * x;
        (out[0], out[1]) = (-2.0 * x / square, 2.0 * x * x / (p[0] * square) - 1.0 / p[0]);
    },
    support: |_| (0.0, INF),
    counts: false,
};

static EXPONENTIAL: Known = Known {
    name: "exponential",
    params: &["mean"],
    checks: &[(0, Gt, 0.0)],
    draw: |p, r| -p[0] * open(r).ln(),
    density: |x, p| -x / p[0] - p[0].ln(),
    slopes: |x, p, out| (out[0], out[1]) = (-1.0 / p[0], (x / p[0] - 1.0) / p[0]),
    support: |_| (0.0, INF),
    counts: false,
};

static GAMMA: Known = Known {
    name: "gamma",
    params: &["shape", "scale"],
    checks: &[(0, Gt, 0.0), (1, Gt, 0.0)],
    draw: |p, r| p[1] * gamma_draw(p[0], r),
    density: |x, p| {
        let grow = if p[0] == 1.0 { 0.0 } else { (p[0] - 1.0) * x.ln() };
        grow - x / p[1] - lgamma(p[0]) - p[0] * p[1].ln()
    },
    slopes: |x, p, out| {
        out[0] = (p[0] - 1.0) / x - 1.0 / p[1];
        out[1] = x.ln() - digamma(p[0]) - p[1].ln();
        out[2] = (x / p[1] - p[0]) / p[1];
    },
    support: |_| (0.0, INF),
    counts: false,
};

static BETA: Known = Known {
    name: "beta",
    params: &["a", "b"],
    checks: &[(0, Gt, 0.0), (1, Gt, 0.0)],
    draw: |p, r| {
        let (x, y) = (gamma_draw(p[0], r), gamma_draw(p[1], r));
        if x + y > 0.0 { x / (x + y) } else { f64::from(r() < p[0] / (p[0] + p[1])) }
    },
    density: |x, p| times_log(p[0] - 1.0, x) + times_log(p[1] - 1.0, 1.0 - x) - lbeta(p[0], p[1]),
    slopes: |x, p, out| {
        let both = digamma(p[0] + p[1]);
        out[0] = (p[0] - 1.0) / x - (p[1] - 1.0) / (1.0 - x);
        out[1] = x.ln() - digamma(p[0]) + both;
        out[2] = (-x).ln_1p() - digamma(p[1]) + both;
    },
    support: |_| (0.0, 1.0),
    counts: false,
};

static STUDENT_T: Known = Known {
    name: "student_t",
    params: &["df", "mu", "sigma"],
    checks: &[(0, Gt, 0.0), (2, Gt, 0.0)],
    draw: |p, r| {
        let z = standard(r);
        p[1] + p[2] * z * (p[0] / (2.0 * gamma_draw(p[0] / 2.0, r))).sqrt()
    },
    density: |x, p| {
        let z = (x - p[1]) / p[2];
        lgamma((p[0] + 1.0) / 2.0)
            - lgamma(p[0] / 2.0)
            - 0.5 * (p[0] * PI).ln()
            - p[2].ln()
            - (p[0] + 1.0) / 2.0 * (z * z / p[0]).ln_1p()
    },
    slopes: |x, p, out| {
        let (df, z) = (p[0], (x - p[1]) / p[2]);
        let pull = (df + 1.0) * z / (df + z * z);
        out[0] = -pull / p[2];
        out[1] = 0.5
            * (digamma((df + 1.0) / 2.0) - digamma(df / 2.0) - 1.0 / df - (z * z / df).ln_1p() + pull * z / df);
        out[2] = pull / p[2];
        out[3] = (pull * z - 1.0) / p[2];
    },
    support: |_| (-INF, INF),
    counts: false,
};

static POISSON: Known = Known {
    name: "poisson",
    params: &["mean"],
    checks: &[(0, Ge, 0.0)],
    draw: |p, r| poisson_draw(p[0], r),
    density: |x, p| times_log(x, p[0]) - p[0] - lgamma(x + 1.0),
    slopes: |x, p, out| (out[0], out[1]) = (0.0, over(x, p[0]) - 1.0),
    support: |_| (0.0, INF),
    counts: true,
};

static BINOMIAL: Known = Known {
    name: "binomial",
    params: &["n", "p"],
    checks: &[(0, Ge, 0.0), (1, Ge, 0.0), (1, Le, 1.0)],
    draw: |p, r| binomial_draw(p[0], p[1], r),
    density: |x, p| {
        let ways = lgamma(p[0] + 1.0) - lgamma(x + 1.0) - lgamma(p[0] - x + 1.0);
        ways + times_log(x, p[1]) + times_log(p[0] - x, 1.0 - p[1])
    },
    // How many trials there were is part of the data, so it has no slope.
    slopes: |x, p, out| {
        (out[0], out[1], out[2]) = (0.0, 0.0, over(x, p[1]) - over(p[0] - x, 1.0 - p[1]));
    },
    support: |p| (0.0, p[0]),
    counts: true,
};

static NEGATIVE_BINOMIAL: Known = Known {
    name: "negative_binomial",
    params: &["mean", "shape"],
    checks: &[(0, Gt, 0.0), (1, Gt, 0.0)],
    draw: |p, r| {
        let mean = gamma_draw(p[1], r) * p[0] / p[1];
        poisson_draw(mean, r)
    },
    density: |x, p| {
        let (m, k) = (p[0], p[1]);
        lgamma(x + k) - lgamma(k) - lgamma(x + 1.0) - k * (m / k).ln_1p() + times_log(x, m / (m + k))
    },
    slopes: |x, p, out| {
        let (m, k) = (p[0], p[1]);
        out[0] = 0.0;
        out[1] = x / m - (x + k) / (m + k);
        out[2] = digamma(x + k) - digamma(k) - (m / k).ln_1p() + (m - x) / (m + k);
    },
    support: |_| (0.0, INF),
    counts: true,
};

/// A log density that the program worked out for itself, as a family whose one
/// parameter it is.
static GIVEN: Known = Known {
    name: "given",
    params: &["log density"],
    checks: &[],
    draw: |_, _| f64::NAN,
    density: |_, p| p[0],
    slopes: |_, _, out| (out[0], out[1]) = (0.0, 1.0),
    support: |_| (-INF, INF),
    counts: false,
};

pub fn given() -> Kind {
    &GIVEN
}

/// The functions of `infer` that make these.
pub const NATIVES: &[(&str, NativeFn)] = &[
    ("log_normal", |h, a| h.law(&LOG_NORMAL, a)),
    ("half_normal", |h, a| h.law(&HALF_NORMAL, a)),
    ("half_cauchy", |h, a| h.law(&HALF_CAUCHY, a)),
    ("exponential", |h, a| h.law(&EXPONENTIAL, a)),
    ("gamma", |h, a| h.law(&GAMMA, a)),
    ("beta", |h, a| h.law(&BETA, a)),
    ("student_t", |h, a| h.law(&STUDENT_T, a)),
    ("poisson", |h, a| h.law(&POISSON, a)),
    ("binomial", |h, a| {
        if let Value::Num(n) = a[0] {
            if n.fract() != 0.0 {
                return fail(format!("binomial wants a whole number of trials, not {n}"));
            }
        }
        h.law(&BINOMIAL, a)
    }),
    ("negative_binomial", |h, a| h.law(&NEGATIVE_BINOMIAL, a)),
];

fn sampled(s: &Sampler) -> Option<(Kind, Vec<f64>)> {
    Some(match s {
        Sampler::Gauss(m, s) => (&GAUSS, vec![*m, *s]),
        Sampler::Uniform(a, b) => (&UNIFORM, vec![*a, *b]),
        Sampler::LogNormal(m, s) => (&LOG_NORMAL, vec![*m, *s]),
        Sampler::Bernoulli(p) => (&BERNOULLI, vec![*p]),
        Sampler::Family(f, p) => (*f, p.clone()),
        _ => return None,
    })
}

/// The family of a distribution, and its parameters, any of which may be on a
/// tape. None when nothing says what its density is, as after arithmetic or
/// conditioning.
pub fn known(v: &Value) -> Option<(Kind, Vec<Value>)> {
    match v {
        Value::Dist(d) if d.factors.is_empty() => {
            let DistSamples::Later(later) = &d.samples else { return None };
            let (kind, p) = sampled(&later.sampler)?;
            Some((kind, p.into_iter().map(Value::Num).collect()))
        }
        Value::Object(_) => {
            let law = v.downcast::<Law>().ok()?;
            Some((sampled(&law.sampler)?.0, law.params.clone()))
        }
        _ => None,
    }
}

/// What was seen, as a number. A bool counts as 0 or 1.
pub fn seen(v: &Value) -> Result<f64> {
    match v {
        Value::Bool(b) => Ok(f64::from(*b)),
        Value::Num(n) if n.is_finite() => Ok(*n),
        Value::Num(n) => fail(format!("an observation is not finite, {n}")),
        _ => fail("an observation has to be a number or a bool"),
    }
}

pub fn no_density(what: &str) -> Error {
    Error::new(format!("{what} has no known density"), 0).hint(
        "name one, as gauss, uniform, bernoulli, `1 to 10` or a function of infer does. \
         Arithmetic on a distribution or conditioning it leaves only samples",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &[(&Known, f64, &[f64])] = &[
        (&GAUSS, 1.3, &[0.5, 2.0]),
        (&UNIFORM, 1.3, &[0.5, 2.0]),
        (&LOG_NORMAL, 1.3, &[0.5, 0.7]),
        (&BERNOULLI, 1.0, &[0.3]),
        (&HALF_NORMAL, 1.3, &[2.0]),
        (&HALF_CAUCHY, 1.3, &[2.0]),
        (&EXPONENTIAL, 1.3, &[2.0]),
        (&GAMMA, 1.3, &[2.5, 0.8]),
        (&BETA, 0.3, &[2.5, 0.8]),
        (&STUDENT_T, 1.3, &[4.0, 0.5, 2.0]),
        (&POISSON, 3.0, &[2.2]),
        (&BINOMIAL, 3.0, &[10.0, 0.4]),
        (&NEGATIVE_BINOMIAL, 3.0, &[2.2, 1.7]),
    ];

    /// scipy 1.18, `logpdf` and `logpmf` at the points above.
    #[test]
    fn densities_match_scipy() {
        for ((family, x, p), want) in ALL.iter().zip(SCIPY) {
            let got = family.log_density(*x, p);
            assert!((got - want).abs() < 1e-12, "{} gives {got}, not {want}", family.name);
        }
    }

    #[test]
    fn slopes_match_differences() {
        for (family, x, p) in ALL {
            let mut slopes = vec![0.0; p.len() + 1];
            family.slopes(*x, p, &mut slopes);
            let h = 1e-6;
            if !family.counts {
                let d = (family.log_density(x + h, p) - family.log_density(x - h, p)) / (2.0 * h);
                assert!((slopes[0] - d).abs() < 1e-7, "{} along x", family.name);
            }
            for i in 0..p.len() {
                if family.name == "binomial" && i == 0 {
                    continue;
                }
                let (mut up, mut down) = (p.to_vec(), p.to_vec());
                up[i] += h;
                down[i] -= h;
                let d = (family.log_density(*x, &up) - family.log_density(*x, &down)) / (2.0 * h);
                assert!((slopes[i + 1] - d).abs() < 1e-7, "{} along {}", family.name, family.params[i]);
            }
        }
    }

    /// The share of draws at each count, against the family's own density.
    #[test]
    fn counts_are_drawn_as_often_as_they_should_be() {
        let mut state = 7_u64;
        let mut random = || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
        };
        let n = 200_000;
        let cases: [(&Known, &[f64], f64); 5] = [
            (&POISSON, &[4.0], 4.0),
            (&POISSON, &[90.0], 88.0),
            (&BINOMIAL, &[300.0, 0.2], 61.0),
            (&BINOMIAL, &[12.0, 0.7], 8.0),
            (&NEGATIVE_BINOMIAL, &[6.0, 2.0], 5.0),
        ];
        for (family, p, at) in cases {
            let hits = (0..n).filter(|_| family.draw(p, &mut random) == at).count() as f64 / f64::from(n);
            let want = family.log_density(at, p).exp();
            let sd = (want * (1.0 - want) / f64::from(n)).sqrt();
            assert!((hits - want).abs() < 5.0 * sd, "{} {p:?} gives {at} {hits} of the time, not {want}", family.name);
        }
    }

    const SCIPY: &[f64] = &[
        -1.6920857137646181,
        -0.4054651081081644,
        -0.8822510606743257,
        -1.2039728043259361,
        -1.1301885332046728,
        -1.497145772867749,
        -1.3431471805599453,
        -0.9582775954861582,
        -1.1842681886791797,
        -1.7720282164548746,
        -1.6263873881352442,
        -1.5371598192023535,
        -2.0886963173442448,
    ];
}
