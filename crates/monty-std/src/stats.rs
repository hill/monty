//! The native half of `stats`: arguments in, checked, and records out. The
//! submodules hold the mathematics and know nothing of monty values.

pub mod cluster;
pub mod describe;
pub mod dist;
pub mod hypothesis;
pub mod regression;
pub mod resample;

use crate::linalg::Matrix;
use dist::{Tails, Urn};
use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::value::{Col, DistSamples, Dist, Shape};
use monty_vm::{Error, Result, Value};
use regression::{Cox, Design, Family, Glm, Linear, Term};
use std::rc::Rc;

pub fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

pub fn need(xs: &[f64], least: usize, what: &str) -> Result<()> {
    if xs.len() >= least {
        Ok(())
    } else {
        fail(format!("{what} needs at least {least} number{}, and got {}", if least == 1 { "" } else { "s" }, xs.len()))
    }
}

/// A quantity in units a reader knows, with its interval.
pub struct Estimate {
    pub what: &'static str,
    pub value: f64,
    pub low: f64,
    pub high: f64,
    pub level: f64,
}

impl Estimate {
    pub fn new(what: &'static str, value: f64, low: f64, high: f64, level: f64) -> Self {
        Estimate { what, value, low, high, level }
    }

    fn value(&self) -> Value {
        record(
            &["what", "value", "low", "high", "level"],
            vec![Value::str(self.what), num(self.value), num(self.low), num(self.high), num(self.level)],
        )
    }
}

pub struct Test {
    pub name: &'static str,
    pub statistic: f64,
    pub df: Option<f64>,
    pub p: f64,
    pub effect: Estimate,
    /// The effect without units, where the effect itself has them.
    pub standard: Option<f64>,
}

impl Test {
    fn value(&self) -> Value {
        record(
            &["name", "statistic", "df", "p", "effect", "standard"],
            vec![
                Value::str(self.name),
                num(self.statistic),
                opt(self.df),
                num(self.p),
                self.effect.value(),
                opt(self.standard),
            ],
        )
    }
}

pub fn record(names: &[&str], values: Vec<Value>) -> Value {
    Value::record(&Shape::new(names), values)
}

fn num(x: f64) -> Value {
    Value::Num(x)
}

fn opt(x: Option<f64>) -> Value {
    Value::opt(x.map(Value::Num))
}

fn grid(rows: Vec<Vec<f64>>) -> Value {
    Value::list(rows.into_iter().map(Value::nums).collect())
}

// ── arguments ──────────────────────────────────────────────────────────

/// Numbers that are all finite.
pub fn nums(v: &Value) -> Result<Vec<f64>> {
    let xs = v.to_nums()?;
    match xs.iter().position(|x| !x.is_finite()) {
        Some(i) => fail(format!("the number at {i} is not finite")),
        None => Ok(xs),
    }
}

fn sample(v: &Value, least: usize, what: &str) -> Result<Vec<f64>> {
    let xs = nums(v)?;
    need(&xs, least, what)?;
    Ok(xs)
}

pub fn elements(v: &Value) -> Result<Vec<Value>> {
    match v {
        Value::Col(c) => Ok(match &**c {
            Col::Num(v) => v.iter().map(|x| Value::Num(*x)).collect(),
            Col::Bool(v) => v.iter().map(|x| Value::Bool(*x)).collect(),
            Col::Str(v) => v.iter().map(|x| Value::Str(x.clone())).collect(),
            Col::Any(v) => v.to_vec(),
        }),
        _ => v.to_values(),
    }
}

fn bools(v: &Value) -> Result<Vec<bool>> {
    elements(v)?.iter().map(Value::as_bool).collect()
}

/// The columns to work on, by name, in the order asked for.
fn chosen(all: Vec<(String, Value)>, using: &Value, what: &str) -> Result<Vec<(String, Value)>> {
    let wanted = elements(using)?;
    if wanted.is_empty() {
        return Ok(all);
    }
    wanted.iter().map(|w| find(&all, w.as_str()?, what)).collect()
}

pub fn find(all: &[(String, Value)], name: &str, what: &str) -> Result<(String, Value)> {
    all.iter().find(|(n, _)| n == name).cloned().ok_or_else(|| {
        let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
        Error::new(format!("{what} has no column '{name}'"), 0).hint(format!("it has {}", names.join(", ")))
    })
}

/// Numbers in rows of one length, with the name of each column.
pub struct Grid {
    pub rows: Vec<Vec<f64>>,
    /// Empty when the rows came as plain lists.
    pub names: Vec<String>,
}

/// The rows of a list of lists, a matrix, a table or a record of lists.
pub fn grid_of(v: &Value, using: &Value, what: &str) -> Result<Grid> {
    let grid = match v {
        Value::Table(_) | Value::Record(_) | Value::Map(_) => {
            let columns = chosen(named(v, what)?, using, what)?;
            let mut lists: Vec<Vec<f64>> = Vec::with_capacity(columns.len());
            for (name, column) in &columns {
                let list = nums(column).map_err(|e| {
                    Error::new(format!("column '{name}': {}", e.message), 0).hint("name the columns to use, as in using: [\"x\", \"y\"]")
                })?;
                if lists.first().is_some_and(|first| first.len() != list.len()) {
                    return fail(format!("column '{name}' has {} numbers and the one before it {}", list.len(), lists[0].len()));
                }
                lists.push(list);
            }
            let n = lists.first().map_or(0, Vec::len);
            Grid {
                rows: (0..n).map(|i| lists.iter().map(|c| c[i]).collect()).collect(),
                names: columns.into_iter().map(|(n, _)| n).collect(),
            }
        }
        _ if !elements(using)?.is_empty() => {
            return Err(Error::new(format!("{what} has no names to choose by, since its rows are lists"), 0)
                .hint("a table has column names"));
        }
        Value::Object(_) => {
            let m = &v.downcast::<Matrix>()?.0;
            Grid { rows: (0..m.nrows()).map(|i| (0..m.ncols()).map(|j| m[(i, j)]).collect()).collect(), names: vec![] }
        }
        _ => Grid { rows: elements(v)?.iter().map(nums).collect::<Result<_>>()?, names: vec![] },
    };
    let width = grid.rows.first().map_or(0, Vec::len);
    if width == 0 {
        return fail(format!("{what} needs at least one row and one column"));
    }
    match grid.rows.iter().position(|r| r.len() != width) {
        Some(i) => fail(format!("{what} wants rows of one length, and row {i} has {} where row 0 has {width}", grid.rows[i].len())),
        None => Ok(grid),
    }
}

pub fn level(v: &Value) -> Result<f64> {
    let l = v.as_num()?;
    if l > 0.0 && l < 1.0 { Ok(l) } else { fail(format!("a confidence level lies between 0 and 1, not {l}")) }
}

/// Lists by name, out of a record, a table or a map. A plain list of lists is
/// named by position.
pub fn named(v: &Value, what: &str) -> Result<Vec<(String, Value)>> {
    match v {
        Value::Record(r) => {
            Ok(r.shape.names.iter().map(|n| n.to_string()).zip(r.values.borrow().iter().cloned()).collect())
        }
        Value::Table(t) => {
            let t = t.borrow();
            Ok(t.shape
                .names
                .iter()
                .zip(&t.cols)
                .map(|(n, c)| (n.to_string(), Value::Col(Rc::new(c.clone()))))
                .collect())
        }
        Value::Map(m) => {
            m.borrow().iter().map(|(k, v)| Ok((k.0.as_str()?.to_string(), v.clone()))).collect::<Result<Vec<_>>>()
        }
        Value::List(_) => Ok(v.to_values()?.into_iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect()),
        _ => Err(Error::new(format!("{what} wants lists by name"), 0).hint("{dose: [1, 2, 4], age: [30, 41, 28]}")),
    }
}

pub fn groups(v: &Value, what: &str) -> Result<(Vec<String>, Vec<Vec<f64>>)> {
    let mut names = Vec::new();
    let mut lists = Vec::new();
    for (name, list) in named(v, what)? {
        lists.push(nums(&list).map_err(|e| Error::new(format!("group '{name}': {}", e.message), 0))?);
        names.push(name);
    }
    Ok((names, lists))
}

pub type Named = Vec<(String, Vec<f64>)>;

/// The numeric columns a named predictor stands for. A bool is 0 or 1. A
/// category becomes one column for each level after the first in sorted
/// order, so every coefficient reads against that first level.
///
/// `known` holds the levels of a model that is already fitted, which new data
/// has to keep to.
pub fn predictor(name: &str, v: &Value, known: Option<&[String]>) -> Result<(Vec<String>, Named)> {
    let bad = |why: String| fail(format!("predictor '{name}' {why}"));
    let Ok(items) = elements(v) else {
        return bad("is not a list".into());
    };
    let mut numbers = Vec::with_capacity(items.len());
    let mut words = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item {
            Value::Num(x) if x.is_finite() => numbers.push(*x),
            Value::Num(_) => return bad(format!("holds a number that is not finite, at {i}")),
            Value::Bool(b) => numbers.push(f64::from(*b)),
            Value::Str(s) => words.push(s.as_str().to_string()),
            Value::Missing => return bad(format!("is missing at {i}")),
            _ => return bad("wants numbers, bools or strings".into()),
        }
    }
    if !words.is_empty() && !numbers.is_empty() {
        return bad("mixes strings with numbers".into());
    }
    if known.is_some_and(|k| k.is_empty() != words.is_empty()) && !items.is_empty() {
        return bad(format!("held {} when the model was fitted", if words.is_empty() { "strings" } else { "numbers" }));
    }
    if words.is_empty() && known.is_none_or(<[String]>::is_empty) {
        return Ok((vec![], vec![(name.to_string(), numbers)]));
    }
    let levels = match known {
        Some(k) => {
            if let Some(w) = words.iter().find(|w| !k.contains(w)) {
                return bad(format!("has the level '{w}', which the model never saw"));
            }
            k.to_vec()
        }
        None => {
            let mut levels = words.clone();
            levels.sort_unstable();
            levels.dedup();
            levels
        }
    };
    if levels.len() < 2 {
        return bad(format!("has one level, '{}', so it explains nothing", levels[0]));
    }
    let columns = levels[1..]
        .iter()
        .map(|l| (format!("{name}[{l}]"), words.iter().map(|w| f64::from(w == l)).collect()))
        .collect();
    Ok((levels, columns))
}

/// A predictor as a fitted model remembers it. The levels are in the order
/// their coefficients are read, the first being the one the rest compare with,
/// and there are none for a predictor made of numbers.
struct Predictor {
    name: String,
    levels: Vec<String>,
}

impl Predictor {
    fn value(&self) -> Value {
        let levels = self.levels.iter().map(|l| Value::str(l.as_str())).collect();
        record(&["name", "levels"], vec![Value::str(self.name.as_str()), Value::list(levels)])
    }

    fn read(v: &Value) -> Result<Predictor> {
        Ok(Predictor {
            name: part(v, "name")?.as_str()?.to_string(),
            levels: elements(&part(v, "levels")?)?.iter().map(|l| l.as_str().map(str::to_string)).collect::<Result<_>>()?,
        })
    }
}

/// The outcome of a model and its predictors, ready to fit.
struct Setup {
    /// The outcomes, or the times and then the events.
    outcomes: Vec<Value>,
    columns: Vec<(String, Vec<f64>)>,
    predictors: Vec<Predictor>,
}

/// An outcome given as a string names one of the columns. The model then
/// takes every other column, or only those in `using`.
fn setup(outcomes: &[Value], data: &Value, using: &Value) -> Result<Setup> {
    let all = named(data, "a model")?;
    let mut taken = Vec::new();
    let mut found = Vec::with_capacity(outcomes.len());
    for v in outcomes {
        found.push(match v {
            Value::Str(name) => {
                taken.push(name.as_str());
                find(&all, name.as_str(), "the data")?.1
            }
            _ => v.clone(),
        });
    }
    let rest = all.iter().filter(|(n, _)| !taken.contains(&n.as_str())).cloned().collect();
    let mut out = Setup { outcomes: found, columns: vec![], predictors: vec![] };
    for (name, list) in chosen(rest, using, "the data")? {
        let (levels, columns) = predictor(&name, &list, None)?;
        out.columns.extend(columns);
        out.predictors.push(Predictor { name, levels });
    }
    Ok(out)
}

fn predictors(ps: &[Predictor]) -> Value {
    Value::list(ps.iter().map(Predictor::value).collect())
}

fn part(v: &Value, name: &str) -> Result<Value> {
    match v {
        Value::Record(r) => r.get(name),
        _ => None,
    }
    .ok_or_else(|| Error::new("this is not a fitted model", 0).hint("ols, logistic, poisson, negative_binomial and cox fit one"))
}

/// What a fitted model expects of new rows. The kind of model shows in the
/// fields it has.
fn predict(a: &[Value]) -> Result<Value> {
    let model = &a[0];
    let known = elements(&part(model, "predictors")?)?.iter().map(Predictor::read).collect::<Result<Vec<_>>>()?;
    let data = named(&a[1], "a prediction")?;
    let mut columns: Vec<Vec<f64>> = Vec::new();
    for p in &known {
        let (name, list) = find(&data, &p.name, "the new data")?;
        columns.extend(predictor(&name, &list, Some(&p.levels))?.1.into_iter().map(|(_, c)| c));
    }
    let beta = elements(&part(model, "terms")?)?
        .iter()
        .map(|t| part(t, "estimate")?.as_num())
        .collect::<Result<Vec<_>>>()?;
    let exposure = nums(&a[2])?;
    let n = columns.first().map_or(exposure.len().max(1), Vec::len);
    if let Some((p, c)) = known.iter().zip(&columns).find(|(_, c)| c.len() != n) {
        return fail(format!("'{}' has {} values and the predictor before it {n}", p.name, c.len()));
    }
    if beta.len() > columns.len() {
        columns.insert(0, vec![1.0; n]);
    }
    let covariance = elements(&part(model, "covariance")?)?.iter().map(nums).collect::<Result<Vec<_>>>()?;
    let mut rows: Vec<Vec<f64>> = (0..n).map(|i| columns.iter().map(|c| c[i]).collect()).collect();
    let (level, single) = (level(&a[4])?, a[3].as_bool()?);
    let field = |name: &str| if let Value::Record(r) = model { r.get(name) } else { None };
    let counts = matches!(field("family"), Some(Value::Str(f)) if f.as_str() != "binomial");
    if !exposure.is_empty() && !counts {
        return fail("only a model of counts has an exposure");
    }
    let offset = offset(&a[2], n)?;
    let (noise, reach, link): (f64, f64, fn(f64) -> f64) = if let Some(sigma) = field("sigma") {
        let reach = dist::t_quantile(0.5 + level / 2.0, part(model, "df")?.as_num()?);
        (if single { sigma.as_num()?.powi(2) } else { 0.0 }, reach, |e| e)
    } else if single {
        return fail("only a linear model gives an interval for one new outcome");
    } else {
        if let Some(centre) = field("centre") {
            let centre = nums(&centre)?;
            rows.iter_mut().for_each(|r| r.iter_mut().zip(&centre).for_each(|(x, c)| *x -= c));
        }
        let link: fn(f64) -> f64 = if field("family").is_some() && !counts { |e| 1.0 / (1.0 + (-e).exp()) } else { f64::exp };
        (0.0, hypothesis::critical(level), link)
    };
    let found = regression::predict(&rows, &offset, &beta, &covariance, noise, reach, link)?;
    Ok(record(&["value", "low", "high"], vec![column(found.value), column(found.low), column(found.high)]))
}

/// The log of the exposure of each row, or zeros when none was given.
fn offset(v: &Value, n: usize) -> Result<Vec<f64>> {
    let xs = nums(v)?;
    if xs.is_empty() {
        return Ok(vec![0.0; n]);
    }
    if xs.len() != n {
        return fail(format!("there are {} exposures for {n} outcomes", xs.len()));
    }
    if xs.iter().any(|x| *x <= 0.0) {
        return fail("an exposure must be above 0");
    }
    Ok(xs.iter().map(|x| x.ln()).collect())
}

fn outcome_counts(v: &Value) -> Result<Vec<f64>> {
    let y = sample(v, 1, "a model")?;
    if y.iter().any(|x| *x < 0.0 || x.fract() != 0.0) {
        return fail("a count model wants whole counts, 0 or more");
    }
    if y.iter().all(|x| *x == 0.0) {
        return fail("every count is 0, so there is nothing to model");
    }
    Ok(y)
}

/// Times above 0 with whether each ended in an event.
fn follow_up(time: &Value, event: &Value) -> Result<(Vec<f64>, Vec<bool>)> {
    let (time, event) = (sample(time, 1, "a survival analysis")?, bools(event)?);
    if time.len() != event.len() {
        return fail(format!("there are {} times and {} events", time.len(), event.len()));
    }
    if time.iter().any(|t| *t < 0.0) {
        return fail("a follow-up time cannot be below 0");
    }
    Ok((time, event))
}

// ── results ────────────────────────────────────────────────────────────

fn terms(ts: &[Term]) -> Value {
    let shape = Shape::new(&["name", "estimate", "se", "statistic", "p", "low", "high"]);
    Value::list(
        ts.iter()
            .map(|t| {
                Value::record(
                    &shape,
                    vec![
                        Value::str(t.name.as_str()),
                        num(t.estimate),
                        num(t.se),
                        num(t.statistic),
                        num(t.p),
                        num(t.low),
                        num(t.high),
                    ],
                )
            })
            .collect(),
    )
}

fn linear(m: Linear, ps: &[Predictor]) -> Value {
    let (f, p) = m.f.unzip();
    record(
        &[
            "terms", "n", "df", "sigma", "r_squared", "adjusted_r_squared", "autocorrelation", "f", "p", "log_likelihood", "aic", "fitted",
            "residuals", "predictors", "covariance",
        ],
        vec![
            terms(&m.terms),
            num(m.n as f64),
            num(m.df),
            num(m.sigma),
            num(m.r_squared),
            num(m.adjusted),
            num(m.autocorrelation),
            opt(f),
            opt(p),
            num(m.log_likelihood),
            num(m.aic),
            column(m.fitted),
            column(m.residuals),
            predictors(ps),
            grid(m.covariance),
        ],
    )
}

fn generalised(m: Glm, ps: &[Predictor]) -> Value {
    record(
        &[
            "family", "terms", "n", "df", "deviance", "null_deviance", "log_likelihood", "aic", "dispersion", "fitted",
            "predictors", "covariance",
        ],
        vec![
            Value::str(m.family),
            terms(&m.terms),
            num(m.n as f64),
            num(m.df),
            num(m.deviance),
            num(m.null_deviance),
            num(m.log_likelihood),
            num(m.aic),
            opt(m.dispersion),
            column(m.fitted),
            predictors(ps),
            grid(m.covariance),
        ],
    )
}

fn hazards(m: Cox, ps: &[Predictor]) -> Value {
    let ratio = 2.0 * (m.log_likelihood - m.null_log_likelihood);
    record(
        &["terms", "n", "events", "log_likelihood", "statistic", "p", "concordance", "predictors", "covariance", "centre"],
        vec![
            terms(&m.terms),
            num(m.n as f64),
            num(m.events as f64),
            num(m.log_likelihood),
            num(ratio),
            num(dist::chi_squared(ratio, m.terms.len() as f64).1),
            num(m.concordance),
            predictors(ps),
            grid(m.covariance),
            Value::nums(m.centres),
        ],
    )
}

// ── distributions ──────────────────────────────────────────────────────

fn probability(p: f64) -> Result<f64> {
    if (0.0..=1.0).contains(&p) { Ok(p) } else { fail(format!("a probability runs from 0 to 1, not {p}")) }
}

fn above_zero(x: f64, what: &str) -> Result<f64> {
    if x > 0.0 && x.is_finite() { Ok(x) } else { fail(format!("{what} must be a finite number above 0, not {x}")) }
}

/// The parameters of one family of distributions, read and checked once for
/// all three of its functions.
#[derive(Clone, Copy)]
enum Law {
    Normal(f64, f64),
    T(f64),
    ChiSquared(f64),
    F(f64, f64),
    Beta(f64, f64),
    Gamma(f64, f64),
    Binomial(f64, f64),
    Poisson(f64),
    NegativeBinomial(f64, f64),
    Hypergeometric(Urn),
}

type Reader = fn(&[Value]) -> Result<Law>;

fn two(a: &[Value]) -> Result<(f64, f64)> {
    Ok((a[0].as_num()?, a[1].as_num()?))
}

const NORMAL: Reader = |a| {
    let (mean, sd) = two(a)?;
    if !mean.is_finite() {
        return fail(format!("the mean must be a finite number, not {mean}"));
    }
    Ok(Law::Normal(mean, above_zero(sd, "the standard deviation")?))
};
/// With infinite degrees of freedom a t is a normal.
const T: Reader = |a| match a[0].as_num()? {
    f64::INFINITY => Ok(Law::Normal(0.0, 1.0)),
    df => Ok(Law::T(above_zero(df, "the degrees of freedom")?)),
};
const CHI_SQUARED: Reader = |a| Ok(Law::ChiSquared(above_zero(a[0].as_num()?, "the degrees of freedom")?));
const F: Reader = |a| {
    let (d1, d2) = two(a)?;
    Ok(Law::F(above_zero(d1, "the degrees of freedom")?, above_zero(d2, "the degrees of freedom")?))
};
const BETA: Reader = |a| {
    let (x, y) = two(a)?;
    Ok(Law::Beta(above_zero(x, "the first shape")?, above_zero(y, "the second shape")?))
};
const GAMMA: Reader = |a| {
    let (shape, rate) = two(a)?;
    Ok(Law::Gamma(above_zero(shape, "the shape")?, above_zero(rate, "the rate")?))
};
const BINOMIAL: Reader = |a| Ok(Law::Binomial(a[0].as_count("the number of trials")? as f64, probability(a[1].as_num()?)?));
const POISSON: Reader = |a| {
    let mean = a[0].as_num()?;
    if mean >= 0.0 && mean.is_finite() { Ok(Law::Poisson(mean)) } else { fail(format!("the mean must be a finite number, 0 or more, not {mean}")) }
};
const NEGATIVE_BINOMIAL: Reader = |a| {
    let (size, prob) = two(a)?;
    Ok(Law::NegativeBinomial(above_zero(size, "the size")?, above_zero(probability(prob)?, "the probability")?))
};
const HYPERGEOMETRIC: Reader = |a| {
    let population = a[0].as_count("the population")? as f64;
    let successes = a[1].as_count("the number of successes")? as f64;
    let draws = a[2].as_count("the number of draws")? as f64;
    if successes > population || draws > population {
        return fail(format!("the successes and the draws cannot outnumber the population of {population}"));
    }
    Ok(Law::Hypergeometric(Urn { population, successes, draws }))
};

impl Law {
    fn density(self, x: f64) -> f64 {
        match self {
            Law::Normal(mean, sd) => dist::normal_pdf((x - mean) / sd) / sd,
            Law::T(df) => dist::t_pdf(x, df),
            Law::ChiSquared(df) => dist::chi_squared_pdf(x, df),
            Law::F(d1, d2) => dist::f_pdf(x, d1, d2),
            Law::Beta(a, b) => dist::beta_pdf(x, a, b),
            Law::Gamma(shape, rate) => dist::gamma_pdf(x, shape, rate),
            Law::Binomial(n, p) => dist::binomial_pmf(x, n, p),
            Law::Poisson(mean) => dist::poisson_pmf(x, mean),
            Law::NegativeBinomial(size, prob) => dist::negative_binomial_pmf(x, size, prob),
            Law::Hypergeometric(urn) => urn.pmf(x),
        }
    }

    fn tails(self, x: f64) -> Tails {
        match self {
            Law::Normal(mean, sd) => dist::normal((x - mean) / sd),
            Law::T(df) => dist::t(x, df),
            Law::ChiSquared(df) => dist::chi_squared(x, df),
            Law::F(d1, d2) => dist::f(x, d1, d2),
            Law::Beta(a, b) => dist::beta(x, a, b),
            Law::Gamma(shape, rate) => dist::gamma(x, shape, rate),
            Law::Binomial(n, p) => dist::binomial(x, n, p),
            Law::Poisson(mean) => dist::poisson(x, mean),
            Law::NegativeBinomial(size, prob) => dist::negative_binomial(x, size, prob),
            Law::Hypergeometric(urn) => urn.cdf(x),
        }
    }

    fn quantile(self, p: f64) -> f64 {
        match self {
            Law::Normal(mean, sd) => mean + sd * dist::normal_quantile(p),
            Law::T(df) => dist::t_quantile(p, df),
            Law::ChiSquared(df) => dist::chi_squared_quantile(p, df),
            Law::F(d1, d2) => dist::f_quantile(p, d1, d2),
            Law::Beta(a, b) => dist::beta_quantile(p, a, b),
            Law::Gamma(shape, rate) => dist::gamma_quantile(p, shape, rate),
            Law::Binomial(n, _) => dist::count_quantile(p, 0.0, n, |k| self.tails(k)),
            Law::Hypergeometric(urn) => dist::count_quantile(p, urn.lowest(), urn.highest(), |k| self.tails(k)),
            Law::Poisson(_) | Law::NegativeBinomial(..) => {
                dist::count_quantile(p, 0.0, f64::INFINITY, |k| self.tails(k))
            }
        }
    }
}

fn density(host: &mut dyn Host, a: &[Value], read: Reader) -> Result<Value> {
    let law = read(&a[1..])?;
    host.each(&a[..1], &mut |x, _| {
        if x.is_nan() {
            return fail("a density wants a number");
        }
        settled(if x.is_infinite() { 0.0 } else { law.density(x) })
    })
}

fn settled(x: f64) -> Result<f64> {
    if x.is_nan() { fail("the calculation did not settle for these parameters") } else { Ok(x) }
}

/// The last argument asks for the upper tail.
fn cumulative(host: &mut dyn Host, a: &[Value], read: Reader) -> Result<Value> {
    let (last, rest) = a.split_last().expect("a cdf takes at least two arguments");
    let (law, upper_tail) = (read(&rest[1..])?, last.as_bool()?);
    host.each(&rest[..1], &mut |x, _| {
        if x.is_nan() {
            return fail("a cdf wants a number");
        }
        let (lower, upper) = law.tails(x);
        settled(if upper_tail { upper } else { lower })
    })
}

fn quantile_of(host: &mut dyn Host, a: &[Value], read: Reader) -> Result<Value> {
    let law = read(&a[1..])?;
    host.each(&a[..1], &mut |p, _| {
        let found = law.quantile(probability(p)?);
        if found.is_infinite() && p > 0.0 && p < 1.0 {
            return fail("the quantile is too large for a number to hold");
        }
        settled(found)
    })
}

// ── posteriors ─────────────────────────────────────────────────────────

fn posterior(samples: Vec<f64>, label: String) -> Value {
    let samples = Rc::new(samples);
    Value::Dist(Rc::new(Dist {
        cache: Default::default(),
        // The buffer lives as long as the distribution, so its address is
        // an identity no other living one shares.
        id: Rc::as_ptr(&samples) as usize,
        samples: DistSamples::Num(samples),
        factors: Vec::new(),
        label: Some(Rc::from(label)),
        via: None,
    }))
}

/// A uniform draw that is never exactly 0, for a quantile to take.
fn open_uniform(host: &mut dyn Host) -> f64 {
    host.random().max(f64::EPSILON / 4.0)
}

/// Marsaglia and Tsang's method.
fn gamma_draw(host: &mut dyn Host, shape: f64) -> f64 {
    if shape < 1.0 {
        let boost = open_uniform(host).powf(1.0 / shape);
        return gamma_draw(host, shape + 1.0) * boost;
    }
    let d = shape - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    loop {
        let z = dist::normal_quantile(open_uniform(host));
        let v = (1.0 + c * z).powi(3);
        if v > 0.0 && open_uniform(host).ln() < 0.5 * z * z + d - d * v + d * v.ln() {
            return d * v;
        }
    }
}

fn posterior_proportion(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let (hits, n) = (a[0].as_count("the successes")? as f64, a[1].as_count("the trials")? as f64);
    if hits > n {
        return fail(format!("{hits} successes do not fit in {n} trials"));
    }
    let alpha = above_zero(a[2].as_num()?, "the prior's successes")? + hits;
    let beta = above_zero(a[3].as_num()?, "the prior's failures")? + n - hits;
    let draws = (0..host.samples())
        .map(|_| {
            let (x, y) = (gamma_draw(host, alpha), gamma_draw(host, beta));
            // Both can underflow under a prior far below 1.
            if x.max(y) > 0.0 { 1.0 / (1.0 + y / x) } else { 1.0 / (1.0 + beta / alpha) }
        })
        .collect();
    Ok(posterior(draws, format!("beta({alpha}, {beta})")))
}

fn posterior_rate(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    // Jeffreys's prior for a rate adds half an event.
    let shape = a[0].as_count("the events")? as f64 + 0.5;
    let exposure = above_zero(a[1].as_num()?, "the exposure")?;
    let draws = (0..host.samples()).map(|_| gamma_draw(host, shape) / exposure).collect();
    Ok(posterior(draws, format!("gamma({shape}, {exposure})")))
}

fn posterior_mean(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let xs = sample(&a[0], 2, "a posterior for a mean")?;
    let (n, mean, sd) = (xs.len() as f64, describe::mean(&xs), describe::sd(&xs));
    if sd == 0.0 {
        return fail("the sample has no spread, so its mean has no posterior");
    }
    let df = n - 1.0;
    let draws = (0..host.samples())
        .map(|_| {
            let z = dist::normal_quantile(open_uniform(host));
            mean + sd / n.sqrt() * z * (df / (2.0 * gamma_draw(host, df / 2.0))).sqrt()
        })
        .collect();
    Ok(posterior(draws, format!("mean of {n} numbers")))
}

// ── the package ────────────────────────────────────────────────────────

fn summary(a: &[Value], least: usize, what: &str, f: fn(&[f64]) -> f64) -> Result<Value> {
    Ok(num(f(&sample(&a[0], least, what)?)))
}

/// Shape measures divide by the spread.
fn shape(a: &[Value], what: &str, f: fn(&[f64]) -> f64) -> Result<Value> {
    let xs = sample(&a[0], 2, what)?;
    if xs.iter().all(|x| *x == xs[0]) {
        return fail(format!("{what} needs numbers that vary"));
    }
    Ok(num(f(&xs)))
}

fn adjust(a: &[Value], f: fn(&[f64]) -> Vec<f64>) -> Result<Value> {
    let ps = a[0].to_nums()?;
    hypothesis::check_p_values(&ps)?;
    Ok(like(&a[0], f(&ps)))
}

/// Numbers in the shape the argument had, a list for a list and a column for
/// a column.
fn like(given: &Value, xs: Vec<f64>) -> Value {
    match given {
        Value::Col(_) => column(xs),
        _ => Value::nums(xs),
    }
}

fn column(xs: Vec<f64>) -> Value {
    Value::Col(Rc::new(Col::Num(Rc::new(xs))))
}

fn tested(t: Result<Test>) -> Result<Value> {
    let t = t?;
    if t.p.is_nan() {
        return fail("the p-value did not settle for these numbers");
    }
    Ok(t.value())
}

fn cell_table(v: &Value) -> Result<Vec<Vec<f64>>> {
    elements(v)?.iter().map(nums).collect()
}

fn two_lists(a: &[Value]) -> Result<(Vec<f64>, Vec<f64>)> {
    Ok((nums(&a[0])?, nums(&a[1])?))
}

pub static PACKAGE: Package = Package {
    name: "stats",
    source: include_str!("../packages/stats.mt"),
    through: &[],
    natives: &[
        ("mean", (|_, a| summary(a, 1, "a mean", describe::mean)) as NativeFn),
        ("median", |_, a| summary(a, 1, "a median", describe::median)),
        ("variance", |_, a| summary(a, 2, "a variance", describe::variance)),
        ("sd", |_, a| summary(a, 2, "a standard deviation", describe::sd)),
        ("skew", |_, a| shape(a, "skewness", describe::skew)),
        ("kurtosis", |_, a| shape(a, "kurtosis", describe::kurtosis)),
        ("mad", |_, a| Ok(num(describe::mad(&sample(&a[0], 1, "a median deviation")?) * a[1].as_num()?))),
        ("quantile", |_, a| {
            let xs = sample(&a[0], 1, "a quantile")?;
            Ok(num(describe::quantile_sorted(&describe::sorted(&xs), probability(a[1].as_num()?)?)))
        }),
        ("quantiles", |_, a| {
            let xs = describe::sorted(&sample(&a[0], 1, "a quantile")?);
            let at = a[1].to_nums()?.into_iter().map(|q| probability(q).map(|q| describe::quantile_sorted(&xs, q)));
            Ok(Value::nums(at.collect::<Result<_>>()?))
        }),
        ("ranks", |_, a| Ok(like(&a[0], describe::ranks(&nums(&a[0])?).0))),
        ("zscores", |_, a| {
            let xs = sample(&a[0], 2, "a z-score")?;
            let (mean, sd) = (describe::mean(&xs), describe::sd(&xs));
            if sd == 0.0 {
                return fail("the sample has no spread, so it has no z-scores");
            }
            Ok(like(&a[0], xs.iter().map(|x| (x - mean) / sd).collect()))
        }),
        ("sem", |_, a| summary(a, 2, "a standard error", |xs| describe::sd(xs) / (xs.len() as f64).sqrt())),
        ("describe", |_, a| {
            let xs = describe::sorted(&sample(&a[0], 2, "a summary")?);
            let [min, q1, median, q3, max] = [0.0, 0.25, 0.5, 0.75, 1.0].map(|q| describe::quantile_sorted(&xs, q));
            let found = [xs.len() as f64, describe::mean(&xs), describe::sd(&xs), min, q1, median, q3, max];
            Ok(record(&["n", "mean", "sd", "min", "q1", "median", "q3", "max"], found.map(num).to_vec()))
        }),
        ("cor", |_, a| {
            let (x, y) = two_lists(a)?;
            Ok(num(hypothesis::correlation(&x, &y, a[2].as_str()?)?))
        }),
        ("cor_test", |_, a| {
            let (x, y) = two_lists(a)?;
            tested(hypothesis::correlation_test(&x, &y, a[2].as_str()?, level(&a[3])?))
        }),
        // distributions
        ("normal_pdf", |h, a| density(h, a, NORMAL)),
        ("normal_cdf", |h, a| cumulative(h, a, NORMAL)),
        ("normal_quantile", |h, a| quantile_of(h, a, NORMAL)),
        ("t_pdf", |h, a| density(h, a, T)),
        ("t_cdf", |h, a| cumulative(h, a, T)),
        ("t_quantile", |h, a| quantile_of(h, a, T)),
        ("chi_squared_pdf", |h, a| density(h, a, CHI_SQUARED)),
        ("chi_squared_cdf", |h, a| cumulative(h, a, CHI_SQUARED)),
        ("chi_squared_quantile", |h, a| quantile_of(h, a, CHI_SQUARED)),
        ("f_pdf", |h, a| density(h, a, F)),
        ("f_cdf", |h, a| cumulative(h, a, F)),
        ("f_quantile", |h, a| quantile_of(h, a, F)),
        ("beta_pdf", |h, a| density(h, a, BETA)),
        ("beta_cdf", |h, a| cumulative(h, a, BETA)),
        ("beta_quantile", |h, a| quantile_of(h, a, BETA)),
        ("gamma_pdf", |h, a| density(h, a, GAMMA)),
        ("gamma_cdf", |h, a| cumulative(h, a, GAMMA)),
        ("gamma_quantile", |h, a| quantile_of(h, a, GAMMA)),
        ("binomial_pmf", |h, a| density(h, a, BINOMIAL)),
        ("binomial_cdf", |h, a| cumulative(h, a, BINOMIAL)),
        ("binomial_quantile", |h, a| quantile_of(h, a, BINOMIAL)),
        ("poisson_pmf", |h, a| density(h, a, POISSON)),
        ("poisson_cdf", |h, a| cumulative(h, a, POISSON)),
        ("poisson_quantile", |h, a| quantile_of(h, a, POISSON)),
        ("negative_binomial_pmf", |h, a| density(h, a, NEGATIVE_BINOMIAL)),
        ("negative_binomial_cdf", |h, a| cumulative(h, a, NEGATIVE_BINOMIAL)),
        ("negative_binomial_quantile", |h, a| quantile_of(h, a, NEGATIVE_BINOMIAL)),
        ("hypergeometric_pmf", |h, a| density(h, a, HYPERGEOMETRIC)),
        ("hypergeometric_cdf", |h, a| cumulative(h, a, HYPERGEOMETRIC)),
        ("hypergeometric_quantile", |h, a| quantile_of(h, a, HYPERGEOMETRIC)),
        // tests
        ("t_test", |_, a| tested(hypothesis::t_one_sample(&nums(&a[0])?, a[1].as_num()?, level(&a[2])?))),
        ("t_test_paired", |_, a| {
            let (x, y) = two_lists(a)?;
            tested(hypothesis::t_paired(&x, &y, level(&a[2])?))
        }),
        ("t_test_two", |_, a| {
            let (x, y) = two_lists(a)?;
            tested(hypothesis::t_two_sample(&x, &y, a[2].as_bool()?, level(&a[3])?))
        }),
        ("mann_whitney", |_, a| {
            let (x, y) = two_lists(a)?;
            tested(hypothesis::mann_whitney(&x, &y, level(&a[2])?))
        }),
        ("wilcoxon", |_, a| tested(hypothesis::wilcoxon(&nums(&a[0])?, a[1].as_num()?, level(&a[2])?))),
        ("wilcoxon_paired", |_, a| {
            let (x, y) = two_lists(a)?;
            hypothesis::same_length(&x, &y, "a paired Wilcoxon test")?;
            let gaps: Vec<f64> = x.iter().zip(&y).map(|(x, y)| x - y).collect();
            tested(hypothesis::wilcoxon(&gaps, 0.0, level(&a[2])?))
        }),
        ("chi_squared_test", |_, a| {
            tested(hypothesis::chi_squared(&cell_table(&a[0])?, a[1].as_bool()?, level(&a[2])?))
        }),
        ("goodness_of_fit", |_, a| {
            let (seen, expected) = two_lists(a)?;
            tested(hypothesis::goodness_of_fit(&seen, &expected, level(&a[2])?))
        }),
        ("fisher_exact", |_, a| tested(hypothesis::fisher(&cell_table(&a[0])?, level(&a[1])?))),
        ("proportion_test", |_, a| {
            let (hits, n) = (a[0].as_count("the successes")?, a[1].as_count("the trials")?);
            tested(hypothesis::proportion(hits as f64, n as f64, a[2].as_num()?, level(&a[3])?))
        }),
        ("shapiro_wilk", |_, a| tested(hypothesis::shapiro(&nums(&a[0])?, level(&a[1])?))),
        ("ks_test", |host, a| {
            let xs = describe::sorted(&nums(&a[0])?);
            let at = xs.iter().map(|x| host.call(&a[1], &[num(*x)])?.as_num()).collect::<Result<Vec<_>>>()?;
            tested(hypothesis::ks_one_sample(&at, level(&a[2])?))
        }),
        ("ks_test_two", |_, a| {
            let (x, y) = two_lists(a)?;
            tested(hypothesis::ks_two_sample(&x, &y, level(&a[2])?))
        }),
        ("anova", |_, a| {
            let (names, lists) = groups(&a[0], "an analysis of variance")?;
            let found = hypothesis::anova(&names, &lists, level(&a[1])?)?;
            let pairs = found
                .pairs
                .iter()
                .map(|p| {
                    record(
                        &["a", "b", "p", "effect"],
                        vec![Value::str(p.a.as_str()), Value::str(p.b.as_str()), num(p.p), p.effect.value()],
                    )
                })
                .collect();
            Ok(record(
                &["statistic", "df_between", "df_within", "p", "effect", "omega_squared", "pairs"],
                vec![
                    num(found.f),
                    num(found.df_between),
                    num(found.df_within),
                    num(found.p),
                    found.effect.value(),
                    num(found.omega_squared),
                    Value::list(pairs),
                ],
            ))
        }),
        ("kruskal_wallis", |_, a| {
            let (_, lists) = groups(&a[0], "a Kruskal-Wallis test")?;
            tested(hypothesis::kruskal(&lists, level(&a[1])?))
        }),
        // many tests
        ("bonferroni", |_, a| adjust(a, |ps| ps.iter().map(|p| (p * ps.len() as f64).min(1.0)).collect())),
        ("holm", |_, a| adjust(a, hypothesis::holm)),
        ("benjamini_hochberg", |_, a| adjust(a, hypothesis::benjamini_hochberg)),
        // models
        ("ols", |_, a| {
            let s = setup(&a[..1], &a[1], &a[2])?;
            let y = sample(&s.outcomes[0], 1, "a model")?;
            let x = Design::new(s.columns, y.len(), a[3].as_bool()?)?;
            let lags = a[4].as_count("lags")?;
            Ok(linear(regression::ols(&y, &x, lags, level(&a[5])?)?, &s.predictors))
        }),
        ("autocorrelation", |_, a| {
            let xs = sample(&a[0], 2, "an autocorrelation")?;
            let lag = a[1].as_count("lag")?;
            if lag >= xs.len() {
                return fail(format!("a lag of {lag} needs more than {lag} values, and there are {}", xs.len()));
            }
            let found = regression::autocorrelation(&xs, lag);
            if found.is_nan() { fail("a sample with no spread has no autocorrelation") } else { Ok(num(found)) }
        }),
        ("logistic", |_, a| {
            let s = setup(&a[..1], &a[1], &a[2])?;
            let y: Vec<f64> = bools(&s.outcomes[0])?.into_iter().map(f64::from).collect();
            if y.iter().all(|v| *v == 0.0) || y.iter().all(|v| *v == 1.0) {
                return fail("a logistic model needs both outcomes to occur");
            }
            let x = Design::new(s.columns, y.len(), true)?;
            let fit = regression::glm(&y, &x, &vec![0.0; y.len()], Family::Binomial, level(&a[3])?)?;
            Ok(generalised(fit, &s.predictors))
        }),
        ("poisson", |_, a| {
            let s = setup(&a[..1], &a[1], &a[2])?;
            let y = outcome_counts(&s.outcomes[0])?;
            let x = Design::new(s.columns, y.len(), true)?;
            let fit = regression::glm(&y, &x, &offset(&a[3], y.len())?, Family::Poisson, level(&a[4])?)?;
            Ok(generalised(fit, &s.predictors))
        }),
        ("negative_binomial", |_, a| {
            let s = setup(&a[..1], &a[1], &a[2])?;
            let y = outcome_counts(&s.outcomes[0])?;
            let x = Design::new(s.columns, y.len(), true)?;
            let fit = regression::negative_binomial(&y, &x, &offset(&a[3], y.len())?, level(&a[4])?)?;
            Ok(generalised(fit, &s.predictors))
        }),
        ("predict", |_, a| predict(a)),
        // survival
        ("kaplan_meier", |_, a| {
            let (time, event) = follow_up(&a[0], &a[1])?;
            let s = regression::kaplan_meier(&time, &event, level(&a[2])?);
            Ok(record(
                &["time", "at_risk", "events", "censored", "survival", "low", "high", "median"],
                vec![
                    Value::nums(s.time),
                    Value::nums(s.at_risk),
                    Value::nums(s.events),
                    Value::nums(s.censored),
                    Value::nums(s.survival),
                    Value::nums(s.low),
                    Value::nums(s.high),
                    opt(s.median),
                ],
            ))
        }),
        ("log_rank", |_, a| {
            let (time, event) = follow_up(&a[0], &a[1])?;
            let treated = bools(&a[2])?;
            if treated.len() != time.len() {
                return fail(format!("there are {} times and {} group labels", time.len(), treated.len()));
            }
            tested(regression::log_rank(&time, &event, &treated, level(&a[3])?))
        }),
        ("cox", |_, a| {
            let s = setup(&a[..2], &a[2], &a[3])?;
            let (time, event) = follow_up(&s.outcomes[0], &s.outcomes[1])?;
            let x = Design::new(s.columns, time.len(), false)?;
            Ok(hazards(regression::cox(&time, &event, &x, level(&a[4])?)?, &s.predictors))
        }),
        // resampling
        ("bootstrap", |host, a| {
            let xs = nums(&a[0])?;
            let rounds = a[2].as_count("the number of rounds")?;
            Ok(resample::bootstrap(host, &xs, &a[1], rounds, level(&a[3])?)?.value())
        }),
        ("permutation_test", |host, a| {
            let (x, y) = two_lists(a)?;
            let rounds = a[3].as_count("the number of rounds")?;
            tested(resample::permutation(host, &x, &y, &a[2], rounds, level(&a[4])?))
        }),
        ("posterior_proportion", posterior_proportion),
        ("posterior_rate", posterior_rate),
        ("posterior_mean", posterior_mean),
        // clustering
        ("kmeans", |host, a| {
            let rows = grid_of(&a[0], &a[3], "k-means")?.rows;
            let (k, starts) = (a[1].as_count("the number of clusters")?, a[2].as_count("the number of starts")?);
            let found = cluster::kmeans(&rows, k, starts, &mut || host.random())?;
            Ok(record(
                &["labels", "centres", "inertia", "iterations"],
                vec![Value::nums(found.labels), grid(found.centres), num(found.inertia), num(found.iterations as f64)],
            ))
        }),
        ("hierarchical", |_, a| {
            let merges = cluster::hierarchical(&grid_of(&a[0], &a[2], "clustering")?.rows, a[1].as_str()?)?;
            let order = cluster::leaf_order(&merges).into_iter().map(|i| i as f64).collect();
            let shape = Shape::new(&["a", "b", "height", "size"]);
            let rows = merges
                .iter()
                .map(|m| {
                    Value::record(&shape, vec![num(m.a as f64), num(m.b as f64), num(m.height), num(m.size as f64)])
                })
                .collect();
            Ok(record(&["merges", "order"], vec![Value::list(rows), Value::nums(order)]))
        }),
        ("cut", |_, a| {
            let Value::Record(tree) = &a[0] else { return fail("cut wants a tree") };
            let merges = tree.get("merges").ok_or_else(|| Error::new("cut wants a tree", 0))?;
            let part = |m: &Value, name: &str| match m {
                Value::Record(r) => r.get(name).unwrap_or(Value::Missing).as_count("a cluster"),
                _ => fail("cut wants a tree"),
            };
            let pairs = merges
                .to_values()?
                .iter()
                .map(|m| Ok((part(m, "a")?, part(m, "b")?)))
                .collect::<Result<Vec<_>>>()?;
            Ok(Value::nums(cluster::cut(&pairs, a[1].as_count("the number of clusters")?)?))
        }),
        ("pca", |_, a| {
            let Grid { rows, names } = grid_of(&a[0], &a[3], "principal components")?;
            let k = match &a[1] {
                Value::Missing => None,
                k => Some(k.as_count("the number of components")?),
            };
            let found = cluster::pca(&rows, k, a[2].as_bool()?)?;
            Ok(record(
                &["scores", "loadings", "variance", "explained", "centre", "scale", "columns"],
                vec![
                    grid(found.scores),
                    grid(found.loadings),
                    Value::nums(found.variance),
                    Value::nums(found.explained),
                    Value::nums(found.centre),
                    Value::nums(found.scale),
                    Value::list(names.iter().map(|n| Value::str(n.as_str())).collect()),
                ],
            ))
        }),
    ],
};

#[cfg(test)]
mod tests;
