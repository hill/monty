//! The native half of `cause`. Every estimate comes with the influence that
//! each row had on it, which gives the standard errors.

mod graph;

use crate::linalg::{least_squares, solve_definite};
use crate::stats::dist::{normal_quantile, normal_two_sided, t_two_sided};
use crate::stats::regression::{glm, Design, Family};
use crate::stats::{elements, fail, find, level, named, predictor, record, Named};
use faer::Mat;
use graph::{bit, members, Graph, Set, MOST};
use monty_vm::native::{NativeFn, Package};
use monty_vm::{Error, Result, Value};

pub static PACKAGE: Package = Package {
    name: "cause",
    source: include_str!("../packages/cause.mt"),
    through: &[],
    natives: &[
        ("graph", (|_, a| parse(&a[0], &a[1])) as NativeFn),
        ("adjustments", |_, a| {
            let (g, x, y) = ends(a)?;
            Ok(Value::list(g.adjustments(x, y).into_iter().map(|s| list(&g, s)).collect()))
        }),
        ("enough", |_, a| {
            let (g, x, y) = ends(a)?;
            Ok(Value::Bool(g.enough(x, y, set(&g, &a[3])?)))
        }),
        ("frontdoor", |_, a| {
            let (g, x, y) = ends(a)?;
            Ok(g.front_door(x, y).map_or(Value::Missing, |s| list(&g, s)))
        }),
        ("separated", |_, a| {
            let g = read(&a[0])?;
            let (x, y) = pair(&g, &a[1], &a[2])?;
            let given = set(&g, &a[3])?;
            if given & (bit(x) | bit(y)) != 0 {
                return fail("one of the two is also given");
            }
            Ok(Value::Bool(g.separated(bit(x), bit(y), given)))
        }),
        ("independences", |_, a| {
            let g = read(&a[0])?;
            let row = |(x, y, s)| {
                record(&["a", "b", "given"], vec![Value::str(name(&g, x)), Value::str(name(&g, y)), list(&g, s)])
            };
            Ok(Value::list(independences(&g).into_iter().map(row).collect()))
        }),
        ("check", |_, a| check(&read(&a[0])?, &a[1])),
        ("_effect", |_, a| effect(a)),
    ],
};

// ── graphs ─────────────────────────────────────────────────────────────

fn name(g: &Graph, i: usize) -> &str {
    &g.names[i]
}

fn list(g: &Graph, s: Set) -> Value {
    Value::list(members(s).map(|i| Value::str(name(g, i))).collect())
}

fn node(g: &Graph, v: &Value) -> Result<usize> {
    let wanted = v.as_str()?;
    g.find(wanted).ok_or_else(|| {
        Error::new(format!("the graph has nothing called '{wanted}'"), 0).hint(format!("it has {}", g.names.join(", ")))
    })
}

fn set(g: &Graph, v: &Value) -> Result<Set> {
    elements(v)?.iter().try_fold(0, |s, v| Ok(s | bit(node(g, v)?)))
}

fn pair(g: &Graph, a: &Value, b: &Value) -> Result<(usize, usize)> {
    let (a, b) = (node(g, a)?, node(g, b)?);
    if a == b { fail(format!("'{}' was given twice", name(g, a))) } else { Ok((a, b)) }
}

fn ends(a: &[Value]) -> Result<(Graph, usize, usize)> {
    let g = read(&a[0])?;
    let (x, y) = pair(&g, &a[1], &a[2])?;
    if g.carriers(x, y) == 0 {
        return fail(format!("no arrows lead from '{}' to '{}', so the graph already says there is no effect", name(&g, x), name(&g, y)));
    }
    Ok((g, x, y))
}

fn field(v: &Value, name: &str) -> Result<Value> {
    match v {
        Value::Record(r) => crate::kernel::field(r, name, "a graph"),
        _ => fail("expected a graph"),
    }
}

fn build(names: Vec<String>, arrows: &[(usize, usize)], hidden: Set) -> Result<Graph> {
    if names.len() > MOST {
        return fail(format!("a graph holds up to {MOST} things, not {}", names.len()));
    }
    let g = Graph::new(names, arrows, hidden);
    match g.cycle() {
        Some(i) => Err(Error::new(format!("the arrows lead from '{}' back to itself", name(&g, i)), 0)
            .hint("give what changes over time a name for each time, as in `mood1 -> sleep1 -> mood2`")),
        None => Ok(g),
    }
}

fn read(v: &Value) -> Result<Graph> {
    let names: Vec<String> =
        elements(&field(v, "nodes")?)?.iter().map(|n| Ok(n.as_str()?.to_string())).collect::<Result<_>>()?;
    let at = |v: &Value| {
        let wanted = v.as_str()?;
        names.iter().position(|n| n == wanted).map_or_else(|| fail(format!("the graph has nothing called '{wanted}'")), Ok)
    };
    if names.len() > MOST {
        return build(names, &[], 0);
    }
    let mut arrows = Vec::new();
    for arrow in elements(&field(v, "arrows")?)? {
        arrows.push((at(&field(&arrow, "from")?)?, at(&field(&arrow, "to")?)?));
    }
    let hidden = elements(&field(v, "hidden")?)?.iter().try_fold(0, |s, v| Ok::<_, Error>(s | bit(at(v)?)))?;
    build(names, &arrows, hidden)
}

fn parse(text: &Value, hidden: &Value) -> Result<Value> {
    let text = text.as_str()?;
    let mut names: Vec<String> = Vec::new();
    let mut unseen: Vec<String> = Vec::new();
    let mut arrows: Vec<(usize, usize)> = Vec::new();
    let mut index = |n: &str| {
        names.iter().position(|m| m == n).unwrap_or_else(|| {
            names.push(n.to_string());
            names.len() - 1
        })
    };
    for chain in text.split([',', ';', '\n']).filter(|c| !c.trim().is_empty()) {
        let mut rest = chain;
        let mut last: Option<(usize, &str)> = None;
        loop {
            let next = ["<->", "->", "<-"].iter().filter_map(|a| rest.find(a).map(|i| (i, *a))).min_by_key(|(i, a)| (*i, 3 - a.len()));
            let word = rest[..next.map_or(rest.len(), |n| n.0)].trim();
            if word.is_empty() || word.contains(['<', '>', '-', '"']) {
                return Err(Error::new(format!("cannot read '{}' as part of a graph", chain.trim()), 0)
                    .hint("a graph reads like \"a -> b -> c, b <- d, a <-> c\", and a name has no `-`"));
            }
            let here = index(word);
            match last {
                Some((before, "->")) => arrows.push((before, here)),
                Some((before, "<-")) => arrows.push((here, before)),
                Some((before, _)) => unseen.push(format!("{before} {here}")),
                None => {}
            }
            let Some((i, arrow)) = next else { break };
            last = Some((here, arrow));
            rest = &rest[i + arrow.len()..];
        }
    }
    let mut hides: Vec<String> = Vec::new();
    for h in elements(hidden)? {
        let h = h.as_str()?;
        if !names.iter().any(|n| n == h) {
            return fail(format!("'{h}' is hidden and has no part in the graph"));
        }
        hides.push(h.to_string());
    }
    for both in unseen {
        let ends: Vec<usize> = both.split(' ').filter_map(|i| i.parse().ok()).collect();
        let cause = format!("({} <-> {})", names[ends[0]], names[ends[1]]);
        if names.contains(&cause) {
            continue;
        }
        names.push(cause.clone());
        hides.push(cause);
        arrows.extend(ends.iter().map(|e| (names.len() - 1, *e)));
    }
    if names.is_empty() {
        return fail("the graph is empty");
    }
    let mut once: Vec<(usize, usize)> = Vec::new();
    for a in arrows {
        if !once.contains(&a) {
            once.push(a);
        }
    }
    build(names.clone(), &once, 0)?;
    let arrow = |(a, b): &(usize, usize)| {
        record(&["from", "to"], vec![Value::str(names[*a].as_str()), Value::str(names[*b].as_str())])
    };
    let strings = |v: &[String]| Value::list(v.iter().map(|s| Value::str(s.as_str())).collect());
    Ok(record(
        &["nodes", "arrows", "hidden"],
        vec![strings(&names), Value::list(once.iter().map(arrow).collect()), strings(&hides)],
    ))
}

fn independences(g: &Graph) -> Vec<(usize, usize, Set)> {
    let seen: Vec<usize> = (0..g.names.len()).filter(|i| g.hidden & bit(*i) == 0).collect();
    let mut out = Vec::new();
    for (k, &a) in seen.iter().enumerate() {
        for &b in &seen[k + 1..] {
            out.extend(g.separators(a, b).into_iter().map(|s| (a, b, s)));
        }
    }
    out
}

// ── data ───────────────────────────────────────────────────────────────

fn columns(data: &[(String, Value)], name: &str) -> Result<Named> {
    let found = find(data, name, "the data")
        .map_err(|e| if e.hint.is_some() { e.hint("name what nobody measured, as in hidden: [\"wealth\"]") } else { e })?;
    let out = predictor(name, &found.1, None)
        .map_err(|e| Error::new(e.message.replacen("predictor ", "", 1), 0))?
        .1;
    Ok(out)
}

fn design(data: &[(String, Value)], g: &Graph, given: Set, n: usize) -> Result<Design> {
    let mut all = Vec::new();
    for i in members(given) {
        all.extend(columns(data, name(g, i))?);
    }
    Design::new(all, n, true)
}

/// Rows of a design, for the products below.
fn rows(d: &Design) -> Vec<Vec<f64>> {
    (0..d.x.nrows()).map(|i| (0..d.x.ncols()).map(|j| d.x[(i, j)]).collect()).collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn mean(x: &[f64]) -> f64 {
    x.iter().sum::<f64>() / x.len() as f64
}

fn regress(y: &[f64], d: &Design) -> Result<Vec<f64>> {
    let y = Mat::from_fn(y.len(), 1, |i, _| y[i]);
    Ok(least_squares(&d.x, &y, &d.names)?.beta)
}

fn residuals(y: &[f64], d: &Design) -> Result<Vec<f64>> {
    let beta = regress(y, d)?;
    Ok(y.iter().zip(d.predict(&beta)).map(|(y, f)| y - f).collect())
}

fn check(g: &Graph, data: &Value) -> Result<Value> {
    let data = named(data, "the data")?;
    let mut found = Vec::new();
    for (a, b, given) in independences(g) {
        let (left, right) = (columns(&data, name(g, a))?, columns(&data, name(g, b))?);
        let n = left[0].1.len();
        let z = design(&data, g, given, n)?;
        let df = n as f64 - z.names.len() as f64 - 1.0;
        if df < 1.0 {
            return fail(format!("{n} rows are too few to test what the graph implies"));
        }
        let (mut cor, mut least) = (0.0_f64, 1.0_f64);
        let tries = (left.len() * right.len()) as f64;
        for (_, x) in &left {
            let rx = residuals(x, &z)?;
            for (_, y) in &right {
                let ry = residuals(y, &z)?;
                let (sx, sy) = (dot(&rx, &rx), dot(&ry, &ry));
                // What the others settle exactly has nothing left to compare.
                if sx <= 1e-20 * dot(x, x) || sy <= 1e-20 * dot(y, y) {
                    continue;
                }
                let r = dot(&rx, &ry) / (sx * sy).sqrt();
                let p = if r.abs() >= 1.0 { 0.0 } else { t_two_sided(r * (df / (1.0 - r * r)).sqrt(), df) };
                if r.abs() > cor.abs() {
                    cor = r;
                }
                least = least.min(p * tries);
            }
        }
        found.push((a, b, given, cor, least.min(1.0)));
    }
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by(|i, j| found[*i].4.total_cmp(&found[*j].4));
    let (mut holm, mut last) = (vec![1.0; found.len()], 0.0_f64);
    for (k, &i) in order.iter().enumerate() {
        last = last.max((found[i].4 * (found.len() - k) as f64).min(1.0));
        holm[i] = last;
    }
    let row = |((a, b, s, cor, p), adjusted): ((usize, usize, Set, f64, f64), f64)| {
        record(
            &["a", "b", "given", "cor", "p", "adjusted", "against"],
            vec![
                Value::str(name(g, a)),
                Value::str(name(g, b)),
                list(g, s),
                Value::Num(cor),
                Value::Num(p),
                Value::Num(adjusted),
                Value::Bool(adjusted < 0.05),
            ],
        )
    };
    Ok(Value::list(found.into_iter().zip(holm).map(row).collect()))
}

// ── effects ────────────────────────────────────────────────────────────

/// An estimate and what each row adds to it, whose mean is 0.
struct Guess {
    value: f64,
    by_row: Vec<f64>,
}

impl Guess {
    fn less(&self, other: &Guess) -> Guess {
        let by_row = self.by_row.iter().zip(&other.by_row).map(|(a, b)| a - b).collect();
        Guess { value: self.value - other.value, by_row }
    }

    /// Its logarithm.
    fn log(&self) -> Guess {
        Guess { value: self.value.ln(), by_row: self.by_row.iter().map(|r| r / self.value).collect() }
    }

    fn se(&self) -> f64 {
        dot(&self.by_row, &self.by_row).sqrt() / self.by_row.len() as f64
    }
}

/// The inverse of the sum of `w x x'`.
fn bread(x: &[Vec<f64>], w: impl Fn(usize) -> f64) -> Result<Vec<Vec<f64>>> {
    let p = x[0].len();
    let mut a = vec![vec![0.0; p]; p];
    for (i, row) in x.iter().enumerate() {
        let w = w(i);
        for j in 0..p {
            for k in 0..p {
                a[j][k] += w * row[j] * row[k];
            }
        }
    }
    solve_definite(&a, &vec![0.0; p])
        .map(|s| s.1)
        .ok_or_else(|| Error::new("the things adjusted for determine each other, so their parts cannot be told apart", 0))
}

fn times(a: &[Vec<f64>], x: &[f64]) -> Vec<f64> {
    a.iter().map(|r| dot(r, x)).collect()
}

/// A model of the outcome in one group, read at everybody.
struct Arm {
    all: Vec<f64>,
    mean: Guess,
}

fn arm(y: &[f64], inside: &[bool], d: &Design, x: &[Vec<f64>], chance: bool) -> Result<Arm> {
    let n = y.len();
    let picked: Vec<usize> = (0..n).filter(|i| inside[*i]).collect();
    let own: Vec<f64> = picked.iter().map(|i| y[*i]).collect();
    if chance && own.iter().all(|v| *v == own[0]) {
        // Everybody there fared alike, which no logistic curve can say.
        return Ok(Arm { all: vec![own[0]; n], mean: Guess { value: own[0], by_row: vec![0.0; n] } });
    }
    let part = Design { names: d.names.clone(), x: Mat::from_fn(picked.len(), d.names.len(), |i, j| x[picked[i]][j]) };
    let beta = if chance {
        glm(&own, &part, &vec![0.0; own.len()], Family::Binomial, 0.95).map(|m| m.terms.iter().map(|t| t.estimate).collect())
    } else {
        regress(&own, &part)
    };
    let beta: Vec<f64> = beta.map_err(|e| {
        Error::new(format!("one of the two groups cannot be modelled alone. {}", e.message), 0)
            .hint("the groups may not overlap, or there are too few in one of them")
    })?;
    let all: Vec<f64> =
        d.predict(&beta).into_iter().map(|e| if chance { Family::Binomial.mean(e) } else { e }).collect();
    let slope = |i: usize| if chance { all[i] * (1.0 - all[i]) } else { 1.0 };
    let inverse = bread(x, |i| if inside[i] { slope(i) } else { 0.0 })?;
    let p = d.names.len();
    let pull: Vec<f64> = (0..p).map(|j| (0..n).map(|i| slope(i) * x[i][j]).sum::<f64>()).collect();
    let pull = times(&inverse, &pull);
    let value = mean(&all);
    let by_row = (0..n)
        .map(|i| all[i] - value + if inside[i] { dot(&pull, &x[i]) * (y[i] - all[i]) } else { 0.0 })
        .collect();
    Ok(Arm { mean: Guess { value, by_row }, all })
}

fn effect(a: &[Value]) -> Result<Value> {
    let (g, x, y) = ends(&[a[0].clone(), a[2].clone(), a[3].clone()])?;
    let data = named(&a[1], "the data")?;
    let level = level(&a[6])?;
    for i in [x, y] {
        if g.hidden & bit(i) != 0 {
            return fail(format!("'{}' is hidden, so the data cannot show its effect", name(&g, i)));
        }
    }
    let one = |i: usize| -> Result<Vec<f64>> {
        let mut c = columns(&data, name(&g, i))?;
        if c.len() > 1 {
            return Err(Error::new(format!("'{}' has more than two values that are words", name(&g, i)), 0)
                .hint("compare two of them at a time"));
        }
        Ok(c.remove(0).1)
    };
    let (cause, outcome) = (one(x)?, one(y)?);
    let n = outcome.len();
    if cause.len() != n {
        return fail(format!("'{}' has {} values and '{}' has {n}", name(&g, x), cause.len(), name(&g, y)));
    }
    let two = |v: &[f64]| v.iter().all(|v| *v == 0.0 || *v == 1.0);
    let (group, chance) = (two(&cause), two(&outcome));
    if cause.iter().all(|v| *v == cause[0]) {
        return fail(format!("'{}' never varies, so its effect cannot be seen", name(&g, x)));
    }

    let mut method = a[4].as_str()?.to_string();
    let own = if matches!(a[5], Value::Missing) { None } else { Some(set(&g, &a[5])?) };
    let given = match own {
        Some(_) if method == "frontdoor" => return fail("the front door takes no `given`"),
        Some(s) if g.hidden & s != 0 => return fail("`given` names something hidden"),
        Some(s) if !g.enough(x, y, s) => {
            return Err(Error::new("adjusting for that leaves the effect mixed with something else", 0)
                .hint("see cause.adjustments"));
        }
        Some(s) => Some(s),
        None if method == "frontdoor" => None,
        None => {
            // The smallest set that the data can supply.
            let held = |s: &Set| members(*s).all(|i| data.iter().any(|(n, _)| n == name(&g, i)));
            let sets = g.adjustments(x, y);
            sets.iter().copied().find(held).or(sets.first().copied())
        }
    };
    if method == "best" {
        method = match given {
            Some(_) if group => "robust",
            Some(_) => "adjustment",
            None => "frontdoor",
        }
        .into();
    }
    let mut trouble: Vec<String> = Vec::new();
    let mut overlap = None;
    let mut ratio = None;
    let (guess, used) = if method == "frontdoor" {
        let Some(through) = g.front_door(x, y) else {
            return Err(Error::new(
                format!("the data cannot give the effect of '{}' on '{}' if the graph is right", name(&g, x), name(&g, y)),
                0,
            )
            .hint("measure more of what causes both, or run an experiment"));
        };
        (front(&data, &g, through, &cause, &outcome)?, through)
    } else {
        let Some(given) = given else {
            return Err(Error::new("no set of measured things is enough to adjust for", 0).hint(
                if g.front_door(x, y).is_some() { "method: \"frontdoor\" can still give it" } else { "see cause.adjustments" },
            ));
        };
        let d = design(&data, &g, given, n)?;
        let rows = rows(&d);
        if !group {
            if method != "adjustment" {
                return Err(Error::new(format!("\"{method}\" compares two groups, and '{}' is a number", name(&g, x)), 0)
                    .hint("use method: \"adjustment\""));
            }
            (slope(&d, &cause, &outcome)?, given)
        } else {
            let (yes, no): (Vec<bool>, Vec<bool>) = cause.iter().map(|c| (*c == 1.0, *c == 0.0)).unzip();
            let odds = glm(&cause, &d, &vec![0.0; n], Family::Binomial, 0.95);
            let odds: Option<Vec<f64>> = match odds {
                Ok(m) => Some(m.fitted),
                Err(e) if method != "adjustment" => {
                    return Err(Error::new(format!("the two groups do not overlap. {}", e.message), 0)
                        .hint("there is nobody to compare some of them with"));
                }
                Err(_) => None,
            };
            let least = odds.as_ref().map_or(0.0, |e| {
                e.iter().zip(&yes).map(|(e, yes)| if *yes { 1.0 - e } else { *e }).fold(1.0, f64::min)
            });
            overlap = Some(least);
            if least < 0.01 {
                trouble.push(
                    "some rows had almost no chance of being in the other group, so the answer for them rests on the model alone"
                        .into(),
                );
            }
            let (one, zero) = if method == "weighting" {
                let e = odds.unwrap_or_default();
                let inverse = bread(&rows, |i| e[i] * (1.0 - e[i]))?;
                let w = |i: usize, up: bool| match (up, yes[i]) {
                    (true, true) => 1.0 / e[i],
                    (false, false) => 1.0 / (1.0 - e[i]),
                    _ => 0.0,
                };
                (weighted(&outcome, &cause, &rows, &e, &inverse, |i| w(i, true)), weighted(&outcome, &cause, &rows, &e, &inverse, |i| w(i, false)))
            } else {
                let (one, zero) = (arm(&outcome, &yes, &d, &rows, chance)?, arm(&outcome, &no, &d, &rows, chance)?);
                if method == "adjustment" {
                    (one.mean, zero.mean)
                } else {
                    let e = odds.unwrap_or_default();
                    (
                        both(&outcome, &one.all, &yes, |i| e[i]),
                        both(&outcome, &zero.all, &no, |i| 1.0 - e[i]),
                    )
                }
            };
            if chance && one.value > 0.0 && zero.value > 0.0 {
                ratio = Some(one.log().less(&zero.log()));
            }
            (one.less(&zero), given)
        }
    };
    let parameters = members(used).count() as f64 + 2.0;
    if (n as f64) < 10.0 * parameters {
        trouble.push(format!("{n} rows are few for this many things, and the interval holds only for many"));
    }
    let se = guess.se();
    if !(se > 0.0) || !guess.value.is_finite() {
        return fail("the outcome follows the cause exactly here, which leaves no spread to judge the effect by");
    }
    let z = normal_quantile(0.5 + level / 2.0);
    let opt = |v: Option<f64>| v.map_or(Value::Missing, Value::Num);
    let at = |side: f64| opt(ratio.as_ref().map(|r| (r.value + side * z * r.se()).exp()));
    Ok(record(
        &[
            "estimate", "se", "low", "high", "p", "ratio", "ratio_low", "ratio_high", "method", "adjusted", "n", "overlap",
            "trouble",
        ],
        vec![
            Value::Num(guess.value),
            Value::Num(se),
            Value::Num(guess.value - z * se),
            Value::Num(guess.value + z * se),
            Value::Num(normal_two_sided(guess.value / se)),
            at(0.0),
            at(-1.0),
            at(1.0),
            Value::str(method),
            list(&g, used),
            Value::Num(n as f64),
            opt(overlap),
            Value::list(trouble.into_iter().map(Value::str).collect()),
        ],
    ))
}

/// The mean of one group weighted to look like everybody. Weights that were
/// estimated know more than the true ones would, so what the score explains
/// of the influence is taken off.
fn weighted(
    y: &[f64],
    cause: &[f64],
    x: &[Vec<f64>],
    e: &[f64],
    inverse: &[Vec<f64>],
    w: impl Fn(usize) -> f64,
) -> Guess {
    let n = y.len();
    let total: f64 = (0..n).map(&w).sum();
    let value = (0..n).map(|i| w(i) * y[i]).sum::<f64>() / total;
    let raw: Vec<f64> = (0..n).map(|i| w(i) * (y[i] - value) * n as f64 / total).collect();
    let score = |i: usize| cause[i] - e[i];
    // How the mean moves with the coefficients of the chances.
    let along: Vec<f64> = (0..x[0].len())
        .map(|j| {
            let sign = |i: usize| if cause[i] == 1.0 { -(1.0 - e[i]) } else { e[i] };
            (0..n).map(|i| raw[i] * sign(i) * x[i][j]).sum()
        })
        .collect();
    let pull = times(inverse, &along);
    let by_row = (0..n).map(|i| raw[i] + dot(&pull, &x[i]) * score(i)).collect();
    Guess { value, by_row }
}

fn both(y: &[f64], model: &[f64], inside: &[bool], chance: impl Fn(usize) -> f64) -> Guess {
    let each: Vec<f64> = (0..y.len())
        .map(|i| model[i] + if inside[i] { (y[i] - model[i]) / chance(i) } else { 0.0 })
        .collect();
    let value = mean(&each);
    Guess { value, by_row: each.iter().map(|e| e - value).collect() }
}

/// What `y` gains for 1 more of `x`, with the rest of the design held.
fn slope(d: &Design, x: &[f64], y: &[f64]) -> Result<Guess> {
    let left = residuals(x, d)?;
    let total = dot(&left, &left);
    if total <= 1e-14 * dot(x, x) {
        return fail("what is adjusted for settles the cause exactly, so its effect cannot be seen");
    }
    let rest = residuals(y, d)?;
    let value = dot(&left, &rest) / total;
    let n = y.len() as f64;
    let by_row = (0..y.len()).map(|i| left[i] * (rest[i] - value * left[i]) * n / total).collect();
    Ok(Guess { value, by_row })
}

/// The product of the two halves of the path, summed over what carries it.
fn front(data: &[(String, Value)], g: &Graph, through: Set, x: &[f64], y: &[f64]) -> Result<Guess> {
    let n = y.len();
    let mut parts = Vec::new();
    for i in members(through) {
        parts.extend(columns(data, name(g, i))?);
    }
    let alone = Design::new(vec![], n, true)?;
    let mut out = Guess { value: 0.0, by_row: vec![0.0; n] };
    for (k, (_, m)) in parts.iter().enumerate() {
        let first = slope(&alone, x, m)?;
        let mut held: Named = parts.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, p)| p.clone()).collect();
        held.push(("the cause".into(), x.to_vec()));
        let second = slope(&Design::new(held, n, true)?, m, y)?;
        out.value += first.value * second.value;
        for i in 0..n {
            out.by_row[i] += first.by_row[i] * second.value + second.by_row[i] * first.value;
        }
    }
    Ok(out)
}
