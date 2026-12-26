//! Linear and generalised linear models, by least squares and by iteratively
//! reweighted least squares.

use super::describe::{mean, sd};
use super::dist;
use super::fail;
use super::hypothesis::critical;
use crate::linalg::{least_squares, solve_definite, LeastSquares};
use crate::math::special::{digamma, lgamma, ln_factorial, softplus, trigamma};
use faer::Mat;
use monty_vm::Result;

/// One coefficient. `estimate` is on the scale of the linear predictor.
pub struct Term {
    pub name: String,
    pub estimate: f64,
    pub se: f64,
    pub statistic: f64,
    pub p: f64,
    pub low: f64,
    pub high: f64,
}

/// Predictors as named columns, with an intercept in front when one is wanted.
pub struct Design {
    pub names: Vec<String>,
    pub x: Mat<f64>,
}

impl Design {
    pub fn new(columns: Vec<(String, Vec<f64>)>, n: usize, intercept: bool) -> Result<Design> {
        let mut names = Vec::new();
        let mut data: Vec<Vec<f64>> = Vec::new();
        if intercept {
            names.push("intercept".to_string());
            data.push(vec![1.0; n]);
        }
        for (name, column) in columns {
            if column.len() != n {
                return fail(format!("predictor '{name}' has {} values and the outcome has {n}", column.len()));
            }
            names.push(name);
            data.push(column);
        }
        if names.is_empty() {
            return fail("a model needs at least one predictor or an intercept");
        }
        Ok(Design { x: Mat::from_fn(n, names.len(), |i, j| data[j][i]), names })
    }

    fn n(&self) -> usize {
        self.x.nrows()
    }

    pub fn predict(&self, beta: &[f64]) -> Vec<f64> {
        (0..self.n()).map(|i| beta.iter().enumerate().map(|(j, b)| self.x[(i, j)] * b).sum()).collect()
    }

    fn has_intercept(&self) -> bool {
        self.names[0] == "intercept"
    }
}

fn column(xs: &[f64]) -> Mat<f64> {
    Mat::from_fn(xs.len(), 1, |i, _| xs[i])
}

/// Estimates with intervals and p-values, from t with `df` degrees of freedom
/// or from the normal when there are none.
pub fn terms(names: &[String], beta: &[f64], covariance: &[Vec<f64>], df: Option<f64>, level: f64) -> Vec<Term> {
    let reach = df.map_or_else(|| critical(level), |df| dist::t_quantile(0.5 + level / 2.0, df));
    names
        .iter()
        .zip(beta)
        .enumerate()
        .map(|(j, (name, &estimate))| {
            let se = covariance[j][j].sqrt();
            let statistic = estimate / se;
            Term {
                name: name.clone(),
                estimate,
                se,
                statistic,
                p: df.map_or_else(|| dist::normal_two_sided(statistic), |df| dist::t_two_sided(statistic, df)),
                low: estimate - reach * se,
                high: estimate + reach * se,
            }
        })
        .collect()
}

pub struct Linear {
    pub terms: Vec<Term>,
    pub covariance: Vec<Vec<f64>>,
    pub n: usize,
    pub df: f64,
    pub sigma: f64,
    pub r_squared: f64,
    pub adjusted: f64,
    /// Between each residual and the one before it.
    pub autocorrelation: f64,
    pub f: Option<(f64, f64)>,
    pub log_likelihood: f64,
    pub aic: f64,
    pub fitted: Vec<f64>,
    pub residuals: Vec<f64>,
}

/// How alike a series is to itself `lag` steps later.
pub fn autocorrelation(xs: &[f64], lag: usize) -> f64 {
    let m = mean(xs);
    let all: f64 = xs.iter().map(|x| (x - m).powi(2)).sum();
    xs.iter().zip(&xs[lag..]).map(|(a, b)| (a - m) * (b - m)).sum::<f64>() / all
}

/// Newey and West's covariance. Neighbours up to `lags` rows apart may share
/// their errors, and count for less the further apart they are.
fn newey_west(design: &Design, residuals: &[f64], unscaled: &[Vec<f64>], lags: usize) -> Vec<Vec<f64>> {
    let (n, p) = (residuals.len(), design.names.len());
    let scores = Mat::from_fn(n, p, |i, j| design.x[(i, j)] * residuals[i]);
    let mut middle = scores.transpose() * &scores;
    for lag in 1..=lags {
        let weight = 1.0 - lag as f64 / (lags as f64 + 1.0);
        let apart = scores.subrows(lag, n - lag).transpose() * scores.subrows(0, n - lag);
        for i in 0..p {
            for j in 0..p {
                middle[(i, j)] += weight * (apart[(i, j)] + apart[(j, i)]);
            }
        }
    }
    let bread = Mat::from_fn(p, p, |i, j| unscaled[i][j]);
    let small = n as f64 / (n - p) as f64;
    let out = &bread * middle * &bread;
    (0..p).map(|i| (0..p).map(|j| small * out[(i, j)]).collect()).collect()
}

/// The F that tests whether every slope is 0, for errors that are not the
/// usual ones.
fn wald(beta: &[f64], covariance: &[Vec<f64>], skip: usize) -> Result<f64> {
    let slopes = &beta[skip..];
    let part: Vec<Vec<f64>> = covariance[skip..].iter().map(|r| r[skip..].to_vec()).collect();
    match solve_definite(&part, slopes) {
        Some((x, _)) => Ok(x.iter().zip(slopes).map(|(a, b)| a * b).sum::<f64>() / slopes.len() as f64),
        None => fail("these lags leave too little to judge the errors by, so use fewer"),
    }
}

/// `lags` above 0 lets the errors of rows that far apart be related.
pub fn ols(y: &[f64], design: &Design, lags: usize, level: f64) -> Result<Linear> {
    let (n, p) = (y.len() as f64, design.names.len() as f64);
    let df = n - p;
    if df < 1.0 {
        return fail(format!("{p} coefficients need more than {p} observations, and there are {n}"));
    }
    let LeastSquares { beta, unscaled } = least_squares(&design.x, &column(y), &design.names)?;
    let fitted = design.predict(&beta);
    let residuals: Vec<f64> = y.iter().zip(&fitted).map(|(y, f)| y - f).collect();
    let rss: f64 = residuals.iter().map(|r| r * r).sum();
    let centre = if design.has_intercept() { mean(y) } else { 0.0 };
    let total: f64 = y.iter().map(|v| (v - centre).powi(2)).sum();
    if total == 0.0 {
        return fail("the outcome never varies, so there is nothing to model");
    }
    // What is left of a perfect fit is rounding, and dividing by it would
    // report certainty that the data does not hold.
    if rss <= total * 1e-28 {
        return fail("the predictors fit the outcome exactly, which leaves no spread to judge them by");
    }
    if lags >= y.len() {
        return fail(format!("{lags} lags need more than {lags} rows, and there are {n}"));
    }
    let noise = rss / df;
    let covariance: Vec<Vec<f64>> = if lags > 0 {
        newey_west(design, &residuals, &unscaled, lags)
    } else {
        unscaled.iter().map(|r| r.iter().map(|v| v * noise).collect()).collect()
    };
    let used = if design.has_intercept() { p - 1.0 } else { p };
    let r_squared = 1.0 - rss / total;
    let f = if used == 0.0 {
        None
    } else if lags > 0 {
        Some(wald(&beta, &covariance, usize::from(design.has_intercept()))?)
    } else {
        Some((total - rss) / used / noise)
    };
    let f = f.map(|f| (f, dist::f(f, used, df).1));
    let log_likelihood = -n / 2.0 * ((2.0 * std::f64::consts::PI * rss / n).ln() + 1.0);
    Ok(Linear {
        terms: terms(&design.names, &beta, &covariance, Some(df), level),
        covariance,
        n: y.len(),
        df,
        sigma: noise.sqrt(),
        r_squared,
        adjusted: 1.0 - (1.0 - r_squared) * (n - p + used) / df,
        autocorrelation: autocorrelation(&residuals, 1),
        f,
        log_likelihood,
        // The error variance is a parameter too.
        aic: 2.0 * (p + 1.0) - 2.0 * log_likelihood,
        fitted,
        residuals,
    })
}

/// What a model says about new rows, on the scale of its outcome.
pub struct Prediction {
    pub value: Vec<f64>,
    pub low: Vec<f64>,
    pub high: Vec<f64>,
}

/// Each row's linear predictor with its interval, taken through `link`. The
/// interval is built on the scale the model is linear in, so one for a chance
/// stays between 0 and 1. `noise` is the variance of a single outcome, for an
/// interval that has to hold one.
pub fn predict(
    rows: &[Vec<f64>],
    offset: &[f64],
    beta: &[f64],
    covariance: &[Vec<f64>],
    noise: f64,
    reach: f64,
    link: fn(f64) -> f64,
) -> Result<Prediction> {
    let mut out = Prediction { value: vec![], low: vec![], high: vec![] };
    for (x, o) in rows.iter().zip(offset) {
        let middle = o + x.iter().zip(beta).map(|(x, b)| x * b).sum::<f64>();
        let spread: f64 = x.iter().zip(covariance).map(|(a, r)| a * r.iter().zip(x).map(|(c, b)| c * b).sum::<f64>()).sum();
        let half = reach * (spread.max(0.0) + noise).sqrt();
        let ends = [middle, middle - half, middle + half].map(link);
        if ends.iter().any(|v| !v.is_finite()) {
            return fail("a prediction this far from the data has no finite interval");
        }
        out.value.push(ends[0]);
        out.low.push(ends[1]);
        out.high.push(ends[2]);
    }
    Ok(out)
}

#[derive(Clone, Copy)]
pub enum Family {
    Binomial,
    Poisson,
    /// Variance mean + mean^2 / theta.
    NegativeBinomial(f64),
}

impl Family {
    pub fn mean(self, eta: f64) -> f64 {
        match self {
            Family::Binomial => 1.0 / (1.0 + (-eta).exp()),
            _ => eta.exp(),
        }
    }

    /// How fast the mean moves with the predictor, and the variance.
    fn slope_and_variance(self, mu: f64) -> (f64, f64) {
        match self {
            Family::Binomial => (mu * (1.0 - mu), mu * (1.0 - mu)),
            Family::Poisson => (mu, mu),
            Family::NegativeBinomial(theta) => (mu, mu + mu * mu / theta),
        }
    }

    fn deviance(self, y: f64, eta: f64) -> f64 {
        let mu = self.mean(eta);
        let y_log = |ratio: f64| if y > 0.0 { y * ratio.ln() } else { 0.0 };
        2.0 * match self {
            Family::Binomial => y * softplus(-eta) + (1.0 - y) * softplus(eta),
            Family::Poisson => y_log(y / mu) - (y - mu),
            Family::NegativeBinomial(theta) => y_log(y / mu) - (y + theta) * ((y + theta) / (mu + theta)).ln(),
        }
    }

    fn log_likelihood(self, y: f64, eta: f64) -> f64 {
        match self {
            Family::Binomial => -(y * softplus(-eta) + (1.0 - y) * softplus(eta)),
            Family::Poisson => y * eta - eta.exp() - ln_factorial(y),
            Family::NegativeBinomial(theta) => {
                let mu = eta.exp();
                lgamma(theta + y) - lgamma(theta) - ln_factorial(y) + theta * (theta / (theta + mu)).ln()
                    + if y > 0.0 { y * (mu / (theta + mu)).ln() } else { 0.0 }
            }
        }
    }
}

pub struct Glm {
    pub family: &'static str,
    pub terms: Vec<Term>,
    pub covariance: Vec<Vec<f64>>,
    pub n: usize,
    pub df: f64,
    pub deviance: f64,
    pub null_deviance: f64,
    pub log_likelihood: f64,
    pub aic: f64,
    /// The variance beyond Poisson, for the negative binomial.
    pub dispersion: Option<f64>,
    pub fitted: Vec<f64>,
}

struct Fit {
    beta: Vec<f64>,
    covariance: Vec<Vec<f64>>,
    eta: Vec<f64>,
    deviance: f64,
}

fn irls(y: &[f64], design: &Design, offset: &[f64], family: Family, start: Option<Vec<f64>>) -> Result<Fit> {
    let (n, p) = (y.len(), design.names.len());
    let mut eta = start.unwrap_or_else(|| {
        y.iter()
            .map(|&v| match family {
                Family::Binomial => ((v + 0.5) / (1.5 - v)).ln(),
                _ => (v + 0.1).ln(),
            })
            .collect()
    });
    let mut last = f64::INFINITY;
    let mut previous: Option<Vec<f64>> = None;
    let mut settled = false;
    for _ in 0..100 {
        let mut x = Mat::zeros(n, p);
        let mut z = Mat::zeros(n, 1);
        for i in 0..n {
            let mu = family.mean(eta[i]);
            let (slope, variance) = family.slope_and_variance(mu);
            let root = (slope * slope / variance).sqrt();
            // A fitted probability of exactly 0 or 1 carries no weight.
            if root > 0.0 && root.is_finite() {
                z[(i, 0)] = root * (eta[i] - offset[i] + (y[i] - mu) / slope);
                (0..p).for_each(|j| x[(i, j)] = root * design.x[(i, j)]);
            }
        }
        // The design has full rank, so only weights that vanish can fail here.
        let Ok(LeastSquares { mut beta, unscaled }) = least_squares(&x, &z, &design.names) else {
            return fail("the predictors separate the outcomes completely, so the coefficients have no finite estimate");
        };
        let mut deviance;
        // A step that makes the fit worse is halved until it does not.
        let mut halvings = 0;
        loop {
            eta = design.predict(&beta).iter().zip(offset).map(|(e, o)| e + o).collect();
            deviance = y.iter().zip(&eta).map(|(&y, &e)| family.deviance(y, e)).sum::<f64>();
            let worse = !deviance.is_finite() || deviance > last * (1.0 + 1e-8) + 1e-8;
            let Some(old) = previous.as_ref().filter(|_| worse && halvings < 30) else { break };
            beta.iter_mut().zip(old).for_each(|(b, o)| *b = (*b + o) / 2.0);
            halvings += 1;
        }
        if !deviance.is_finite() {
            return fail("the model did not converge, because its fitted values overflowed");
        }
        if (deviance - last).abs() < 1e-11 * (deviance.abs() + 0.1) {
            // The deviance is flat at its minimum, so it settles while the
            // coefficients still have half their digits. One more step
            // doubles them, and takes the weights at the answer.
            if settled {
                refuse_separation(design, &unscaled)?;
                return Ok(Fit { beta, covariance: unscaled, eta, deviance });
            }
            settled = true;
        }
        last = deviance;
        previous = Some(beta);
    }
    fail("the model did not converge in 100 steps")
}

/// When a predictor settles the outcome on its own, its coefficient has no
/// finite estimate. The iteration still stops, on a coefficient that is large
/// for no reason but the tolerance and a standard error that is far larger.
fn refuse_separation(design: &Design, covariance: &[Vec<f64>]) -> Result<()> {
    for (j, name) in design.names.iter().enumerate() {
        let column: Vec<f64> = (0..design.n()).map(|i| design.x[(i, j)]).collect();
        let spread = if name == "intercept" { 1.0 } else { sd(&column) };
        if covariance[j][j].sqrt() * spread > 100.0 {
            return fail(format!("'{name}' separates the outcomes completely, so its coefficient has no finite estimate"));
        }
    }
    Ok(())
}

pub fn glm(
    y: &[f64],
    design: &Design,
    offset: &[f64],
    family: Family,
    level: f64,
) -> Result<Glm> {
    if y.len() < design.names.len() {
        return fail(format!("{} coefficients need at least as many observations, and there are {}", design.names.len(), y.len()));
    }
    least_squares(&design.x, &column(y), &design.names)?;
    let fit = irls(y, design, offset, family, None)?;
    finish(y, design, offset, family, fit, level)
}

fn finish(y: &[f64], design: &Design, offset: &[f64], family: Family, fit: Fit, level: f64) -> Result<Glm> {
    let null_deviance = if design.has_intercept() {
        let only = Design::new(Vec::new(), y.len(), true)?;
        irls(y, &only, offset, family, None)?.deviance
    } else {
        y.iter().zip(offset).map(|(&y, &o)| family.deviance(y, o)).sum()
    };
    let log_likelihood: f64 = y.iter().zip(&fit.eta).map(|(&y, &e)| family.log_likelihood(y, e)).sum();
    let (name, extra, dispersion) = match family {
        Family::Binomial => ("binomial", 0.0, None),
        Family::Poisson => ("poisson", 0.0, None),
        Family::NegativeBinomial(theta) => ("negative binomial", 1.0, Some(1.0 / theta)),
    };
    Ok(Glm {
        family: name,
        terms: terms(&design.names, &fit.beta, &fit.covariance, None, level),
        covariance: fit.covariance,
        n: y.len(),
        df: (y.len() - design.names.len()) as f64,
        deviance: fit.deviance,
        null_deviance,
        log_likelihood,
        aic: 2.0 * (design.names.len() as f64 + extra) - 2.0 * log_likelihood,
        dispersion,
        fitted: fit.eta.iter().map(|&e| family.mean(e)).collect(),
    })
}

/// The dispersion and the coefficients in turn until both settle, as MASS's
/// `glm.nb` does. Counts no more spread than Poisson get a dispersion of 0,
/// so a scan over many genes does not stop at a quiet one.
pub fn negative_binomial(y: &[f64], design: &Design, offset: &[f64], level: f64) -> Result<Glm> {
    least_squares(&design.x, &column(y), &design.names)?;
    let poisson = irls(y, design, offset, Family::Poisson, None)?;
    let mut mu: Vec<f64> = poisson.eta.iter().map(|e| e.exp()).collect();
    let mut eta = poisson.eta.clone();
    let mut last = f64::INFINITY;
    for _ in 0..200 {
        let Some(theta) = most_likely_theta(y, &mu) else {
            let mut out = finish(y, design, offset, Family::Poisson, poisson, level)?;
            out.family = "negative binomial";
            out.dispersion = Some(0.0);
            out.aic += 2.0;
            return Ok(out);
        };
        let family = Family::NegativeBinomial(theta);
        let fit = irls(y, design, offset, family, Some(eta))?;
        mu = fit.eta.iter().map(|e| e.exp()).collect();
        let value: f64 = y.iter().zip(&fit.eta).map(|(&y, &e)| family.log_likelihood(y, e)).sum();
        if (value - last).abs() < 1e-10 * (value.abs() + 1.0) {
            return finish(y, design, offset, family, fit, level);
        }
        last = value;
        eta = fit.eta;
    }
    fail("the dispersion did not converge in 200 steps")
}

/// The theta that makes the counts likeliest given their means, or None when
/// the likelihood only rises towards Poisson.
fn most_likely_theta(y: &[f64], mu: &[f64]) -> Option<f64> {
    let score = |theta: f64| {
        y.iter()
            .zip(mu)
            .map(|(&y, &m)| {
                digamma(theta + y) - digamma(theta) + theta.ln() + 1.0 - (theta + m).ln() - (y + theta) / (m + theta)
            })
            .sum::<f64>()
    };
    let curve = |theta: f64| {
        y.iter()
            .zip(mu)
            .map(|(&y, &m)| {
                trigamma(theta + y) - trigamma(theta) + 1.0 / theta - 2.0 / (m + theta) + (y + theta) / (m + theta).powi(2)
            })
            .sum::<f64>()
    };
    // The sign of the score as theta grows, from the leading term of its
    // expansion in 1 / theta. The sum itself is lost to rounding out there.
    let excess: f64 = y.iter().zip(mu).map(|(y, m)| (y - m).powi(2) - y).sum();
    if excess <= 0.0 {
        return None;
    }
    let (mut low, mut high) = (1e-8_f64, 1e7_f64);
    if score(low) < 0.0 {
        return Some(low);
    }
    let pairs = y.len() as f64;
    let mut theta = (pairs / y.iter().zip(mu).map(|(y, m)| (y / m - 1.0).powi(2)).sum::<f64>()).clamp(1e-4, 1e4);
    for _ in 0..200 {
        let s = score(theta);
        if s > 0.0 { low = theta } else { high = theta }
        let mut next = theta - s / curve(theta);
        if !(next > low && next < high) {
            next = (low * high).sqrt();
        }
        if (next - theta).abs() < 1e-12 * theta {
            return Some(next);
        }
        theta = next;
    }
    Some(theta)
}

// ── survival ───────────────────────────────────────────────────────────

pub struct Cox {
    pub terms: Vec<Term>,
    pub covariance: Vec<Vec<f64>>,
    /// The mean of each covariate, where the relative hazard is 1.
    pub centres: Vec<f64>,
    pub n: usize,
    pub events: usize,
    pub log_likelihood: f64,
    pub null_log_likelihood: f64,
    pub concordance: f64,
}

/// Cox's proportional hazards by Newton's method, with Efron's handling of
/// tied event times.
pub fn cox(time: &[f64], event: &[bool], design: &Design, level: f64) -> Result<Cox> {
    let (n, p) = (time.len(), design.names.len());
    let events = event.iter().filter(|e| **e).count();
    if events == 0 {
        return fail("a Cox model needs at least one event");
    }
    // The partial likelihood ignores any constant, and centring keeps the
    // exponentials in range.
    let centres: Vec<f64> =
        (0..p).map(|j| mean(&(0..n).map(|i| design.x[(i, j)]).collect::<Vec<_>>())).collect();
    let x: Vec<Vec<f64>> = (0..n).map(|i| (0..p).map(|j| design.x[(i, j)] - centres[j]).collect()).collect();
    for (j, name) in design.names.iter().enumerate() {
        if x.iter().all(|r| r[j] == 0.0) {
            return fail(format!("'{name}' never varies, so it has no hazard ratio"));
        }
    }
    let mut latest_first: Vec<usize> = (0..n).collect();
    latest_first.sort_by(|&a, &b| time[b].total_cmp(&time[a]));

    let evaluate = |beta: &[f64]| {
        let risk: Vec<f64> = x.iter().map(|r| r.iter().zip(beta).map(|(v, b)| v * b).sum::<f64>()).collect();
        let mut value = 0.0;
        let mut slope = vec![0.0; p];
        let mut information = vec![vec![0.0; p]; p];
        let (mut s0, mut s1, mut s2) = (0.0, vec![0.0; p], vec![vec![0.0; p]; p]);
        let mut at = 0;
        while at < n {
            let now = time[latest_first[at]];
            let (mut d0, mut d1, mut d2) = (0.0, vec![0.0; p], vec![vec![0.0; p]; p]);
            let mut deaths = 0;
            while at < n && time[latest_first[at]] == now {
                let i = latest_first[at];
                let w = risk[i].exp();
                s0 += w;
                for j in 0..p {
                    s1[j] += w * x[i][j];
                    (0..=j).for_each(|k| s2[j][k] += w * x[i][j] * x[i][k]);
                }
                if event[i] {
                    deaths += 1;
                    value += risk[i];
                    d0 += w;
                    for j in 0..p {
                        slope[j] += x[i][j];
                        d1[j] += w * x[i][j];
                        (0..=j).for_each(|k| d2[j][k] += w * x[i][j] * x[i][k]);
                    }
                }
                at += 1;
            }
            for l in 0..deaths {
                let share = l as f64 / deaths as f64;
                let total = s0 - share * d0;
                value -= total.ln();
                let centre: Vec<f64> = (0..p).map(|j| (s1[j] - share * d1[j]) / total).collect();
                for j in 0..p {
                    slope[j] -= centre[j];
                    for k in 0..=j {
                        information[j][k] += (s2[j][k] - share * d2[j][k]) / total - centre[j] * centre[k];
                    }
                }
            }
        }
        for j in 0..p {
            for k in 0..j {
                information[k][j] = information[j][k];
            }
        }
        (value, slope, information)
    };

    let mut beta = vec![0.0; p];
    let (mut value, mut slope, mut information) = evaluate(&beta);
    let null = value;
    let mut settled = false;
    let singular = "a covariate is a combination of the others, or settles the order of events on its own";
    for _ in 0..50 {
        let Some((step, inverse)) = solve_definite(&information, &slope) else {
            return fail(singular);
        };
        let mut scale = 1.0;
        let (next, found) = loop {
            let next: Vec<f64> = beta.iter().zip(&step).map(|(b, s)| b + scale * s).collect();
            let found = evaluate(&next);
            if found.0.is_finite() && found.0 >= value - 1e-9 * value.abs() || scale < 1e-6 {
                break (next, found);
            }
            scale /= 2.0;
        };
        let change = (found.0 - value).abs();
        beta = next;
        (value, slope, information) = found;
        if !settled {
            settled = change <= 1e-12 * (value.abs() + 1.0);
        } else {
            for (j, name) in design.names.iter().enumerate() {
                let spread = sd(&x.iter().map(|r| r[j]).collect::<Vec<_>>());
                if inverse[j][j].sqrt() * spread > 100.0 {
                    return fail(format!("'{name}' settles the order of events completely, so its hazard ratio has no finite estimate"));
                }
            }
            let covariance = solve_definite(&information, &slope).map_or(inverse, |(_, i)| i);
            let risk: Vec<f64> = x.iter().map(|r| r.iter().zip(&beta).map(|(v, b)| v * b).sum()).collect();
            return Ok(Cox {
                terms: terms(&design.names, &beta, &covariance, None, level),
                covariance,
                centres,
                n,
                events,
                log_likelihood: value,
                null_log_likelihood: null,
                concordance: concordance(time, event, &risk),
            });
        }
    }
    fail("the Cox model did not converge in 50 steps")
}

/// Of the pairs whose order of failure is known, the share where the higher
/// risk failed first. A tied risk counts as half.
fn concordance(time: &[f64], event: &[bool], risk: &[f64]) -> f64 {
    let n = time.len();
    let mut levels = risk.to_vec();
    levels.sort_unstable_by(f64::total_cmp);
    levels.dedup();
    let slot: Vec<usize> = risk.iter().map(|r| levels.partition_point(|l| l < r)).collect();
    // A Fenwick tree over the distinct risks counts everyone still at risk.
    let mut tree = vec![0.0; levels.len() + 1];
    let add = |tree: &mut Vec<f64>, at: usize| {
        let mut i = at + 1;
        while i < tree.len() {
            tree[i] += 1.0;
            i += i & i.wrapping_neg();
        }
    };
    let below = |tree: &[f64], at: usize| {
        let (mut i, mut sum) = (at, 0.0);
        while i > 0 {
            sum += tree[i];
            i &= i - 1;
        }
        sum
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| time[b].total_cmp(&time[a]));
    let (mut good, mut pairs, mut seen) = (0.0, 0.0, 0.0);
    let mut at = 0;
    while at < n {
        let end = at + order[at..].iter().take_while(|&&i| time[i] == time[order[at]]).count();
        // Someone censored at this very time outlived the event.
        for &i in order[at..end].iter().filter(|&&i| !event[i]) {
            add(&mut tree, slot[i]);
            seen += 1.0;
        }
        for &i in order[at..end].iter().filter(|&&i| event[i]) {
            let lower = below(&tree, slot[i]);
            let tied = below(&tree, slot[i] + 1) - lower;
            good += lower + tied / 2.0;
            pairs += seen;
        }
        for &i in order[at..end].iter().filter(|&&i| event[i]) {
            add(&mut tree, slot[i]);
            seen += 1.0;
        }
        at = end;
    }
    if pairs == 0.0 { 0.5 } else { good / pairs }
}

pub struct Survival {
    pub time: Vec<f64>,
    pub at_risk: Vec<f64>,
    pub events: Vec<f64>,
    pub censored: Vec<f64>,
    pub survival: Vec<f64>,
    pub low: Vec<f64>,
    pub high: Vec<f64>,
    pub median: Option<f64>,
}

/// The Kaplan-Meier curve at every distinct time, with Greenwood's variance
/// and an interval on the log-log scale, which never leaves 0 to 1.
pub fn kaplan_meier(time: &[f64], event: &[bool], level: f64) -> Survival {
    let mut order: Vec<usize> = (0..time.len()).collect();
    order.sort_by(|&a, &b| time[a].total_cmp(&time[b]));
    let z = critical(level);
    let mut out = Survival {
        time: vec![],
        at_risk: vec![],
        events: vec![],
        censored: vec![],
        survival: vec![],
        low: vec![],
        high: vec![],
        median: None,
    };
    let (mut alive, mut greenwood) = (1.0_f64, 0.0);
    let mut at = 0;
    while at < order.len() {
        let now = time[order[at]];
        let end = at + order[at..].iter().take_while(|&&i| time[i] == now).count();
        let risk = (order.len() - at) as f64;
        let deaths = order[at..end].iter().filter(|&&i| event[i]).count() as f64;
        alive *= 1.0 - deaths / risk;
        greenwood += deaths / (risk * (risk - deaths));
        let (low, high) = if alive == 1.0 || alive == 0.0 {
            (alive, alive)
        } else {
            let reach = (z * greenwood.sqrt() / alive.ln()).abs();
            (alive.powf(reach.exp()), alive.powf((-reach).exp()))
        };
        out.time.push(now);
        out.at_risk.push(risk);
        out.events.push(deaths);
        out.censored.push((end - at) as f64 - deaths);
        out.survival.push(alive);
        out.low.push(low);
        out.high.push(high);
        if out.median.is_none() && alive <= 0.5 + 1e-12 {
            out.median = Some(now);
        }
        at = end;
    }
    out
}

/// The log-rank chi-squared for two groups, with the hazard ratio of the
/// first group to the second by Peto's one-step estimate.
pub fn log_rank(time: &[f64], event: &[bool], first: &[bool], level: f64) -> Result<super::Test> {
    let (all, inside) = (time.len(), first.iter().filter(|g| **g).count());
    if inside == 0 || inside == all {
        return fail("a log-rank test compares two groups, and everyone here is in one");
    }
    let mut order: Vec<usize> = (0..all).collect();
    order.sort_by(|&a, &b| time[a].total_cmp(&time[b]));
    let (mut n, mut n1) = (all as f64, inside as f64);
    let (mut excess, mut variance) = (0.0, 0.0);
    let mut at = 0;
    while at < all {
        let end = at + order[at..].iter().take_while(|&&i| time[i] == time[order[at]]).count();
        let group = &order[at..end];
        let d = group.iter().filter(|&&i| event[i]).count() as f64;
        let d1 = group.iter().filter(|&&i| event[i] && first[i]).count() as f64;
        excess += d1 - d * n1 / n;
        if n > 1.0 {
            variance += d * (n1 / n) * (1.0 - n1 / n) * (n - d) / (n - 1.0);
        }
        n -= group.len() as f64;
        n1 -= group.iter().filter(|&&i| first[i]).count() as f64;
        at = end;
    }
    if variance == 0.0 {
        return fail("a log-rank test needs an event while both groups are at risk");
    }
    let statistic = excess * excess / variance;
    let (log_ratio, reach) = (excess / variance, critical(level) / variance.sqrt());
    Ok(super::Test {
        name: "Log-rank test",
        statistic,
        df: Some(1.0),
        p: dist::chi_squared(statistic, 1.0).1,
        effect: super::Estimate::new(
            "hazard ratio",
            log_ratio.exp(),
            (log_ratio - reach).exp(),
            (log_ratio + reach).exp(),
            level,
        ),
        standard: None,
    })
}
