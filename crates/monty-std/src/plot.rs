//! The native half of `plot`. A chart is a list of layers over two axes, and
//! `svg` and `text` each draw the same chart.

mod svg;
mod text;

use crate::stats::describe::{quantile_sorted, sorted};
use crate::stats::{Grid, elements, fail, grid_of, nums};
use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::value::Object;
use monty_vm::{Error, Result, Rich, Value};
use std::any::Any;

pub static PACKAGE: Package = Package {
    name: "plot",
    source: include_str!("../packages/plot.mt"),
    through: &[],
    natives: &[
        ("scatter", (|_, a| scatter(a).map(value)) as NativeFn),
        ("line", |_, a| line(a).map(value)),
        ("band", |_, a| band(a).map(value)),
        ("histogram", |_, a| histogram(a).map(value)),
        ("bar", |_, a| bar(a).map(value)),
        ("box", |_, a| boxes(a).map(value)),
        ("heatmap", |_, a| heatmap(a).map(value)),
        ("volcano", |_, a| volcano(a).map(value)),
        ("manhattan", |_, a| manhattan(a).map(value)),
        ("over", |_, a| over(chart(&a[0])?, chart(&a[1])?).map(value)),
        ("rule", |_, a| {
            let mut c = chart(&a[0])?.clone();
            let label = words(&a[3])?;
            for (v, across) in [(&a[1], false), (&a[2], true)] {
                if !matches!(v, Value::Missing) {
                    let at = finite(v)?;
                    let axis = if across { &mut c.y } else { &mut c.x };
                    axis.include(at);
                    c.rules.push(Rule { at, across, label: label.clone() });
                }
            }
            Ok(value(c))
        }),
        ("interactive", |_, a| {
            let mut copy = chart(&a[0])?.clone();
            copy.interactive = true;
            Ok(value(copy))
        }),
        ("_is_interactive", |_, a| Ok(Value::Bool(chart(&a[0])?.interactive))),
        ("html", |_, a| Ok(Value::str(svg::html::render(chart(&a[0])?)))),
        ("svg", |_, a| Ok(Value::str(svg::render(chart(&a[0])?)))),
        ("text", |_, a| Ok(Value::str(text::render(chart(&a[0])?)))),
    ],
};

/// Colours that stay apart for every reader run out after this many.
const MOST_GROUPS: usize = 8;

#[derive(Clone, Default, PartialEq)]
pub struct Axis {
    pub label: String,
    pub low: f64,
    pub high: f64,
    /// Names at 0, 1, 2 and on, for an axis of categories.
    pub categories: Vec<String>,
    /// Ticks that a nice step would not find, as (position, name).
    pub marks: Vec<(f64, String)>,
    /// Whether the data starts from a baseline, which is drawn flush.
    pub grounded: bool,
}

impl Axis {
    fn of(label: String, values: impl IntoIterator<Item = f64>) -> Axis {
        let mut axis = Axis { label, low: f64::INFINITY, high: f64::NEG_INFINITY, ..Axis::default() };
        values.into_iter().for_each(|v| axis.include(v));
        axis
    }

    fn named(label: String, categories: Vec<String>) -> Axis {
        Axis { label, low: -0.5, high: categories.len() as f64 - 0.5, categories, ..Axis::default() }
    }

    fn include(&mut self, v: f64) {
        self.low = self.low.min(v);
        self.high = self.high.max(v);
    }

    fn grounded(mut self) -> Axis {
        self.include(0.0);
        self.grounded = true;
        self
    }

    /// The range to draw, with room around the data so that no mark sits on
    /// the frame.
    pub fn span(&self) -> (f64, f64) {
        if !self.categories.is_empty() {
            return (self.low, self.high);
        }
        let width = self.high - self.low;
        if width <= 0.0 {
            let pad = if self.low == 0.0 { 1.0 } else { self.low.abs() * 0.1 };
            return (self.low - pad, self.high + pad);
        }
        let pad = width * 0.04;
        let low = if self.grounded && self.low == 0.0 { 0.0 } else { self.low - pad };
        let high = if self.grounded && self.high == 0.0 { 0.0 } else { self.high + pad };
        (low, high)
    }

    /// Positions and names of the ticks, about `count` of them.
    pub fn ticks(&self, count: usize) -> Vec<(f64, String)> {
        if !self.categories.is_empty() {
            return self.categories.iter().enumerate().map(|(i, c)| (i as f64, c.clone())).collect();
        }
        if !self.marks.is_empty() {
            return self.marks.clone();
        }
        let (low, high) = self.span();
        let rough = (high - low) / count.max(1) as f64;
        let size = 10f64.powf(rough.log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0].map(|m| m * size).into_iter().find(|s| *s >= rough * 0.7).unwrap_or(rough);
        let first = (low / step - 1e-9).ceil();
        let last = (high / step + 1e-9).floor();
        let largest = low.abs().max(high.abs());
        (0..=(last - first).max(0.0) as usize)
            .map(|i| {
                let at = (first + i as f64) * step;
                (at, tick_name(at, step, largest))
            })
            .collect()
    }
}

fn tick_name(at: f64, step: f64, largest: f64) -> String {
    let places = |step: f64| (-(step.log10() + 1e-9).floor()).max(0.0) as usize;
    if at.abs() < step * 1e-9 {
        return "0".into();
    }
    if step < 1e-4 || largest >= 1e15 {
        return crate::linalg::brief(at);
    }
    for (unit, name) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if largest >= 10.0 * unit || (largest >= unit && unit > 1e3) {
            return format!("{:.*}{name}", places(step / unit), at / unit);
        }
    }
    format!("{at:.*}", places(step))
}

#[derive(Clone, PartialEq)]
pub struct Summary {
    pub at: f64,
    pub low: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub high: f64,
    pub outliers: Vec<f64>,
}

#[derive(Clone, PartialEq)]
pub enum Mark {
    Points(Vec<(f64, f64)>),
    Line(Vec<(f64, f64)>),
    /// (x, low, high) along x.
    Band(Vec<(f64, f64, f64)>),
    /// (left, right, height) from a baseline of 0.
    Bars(Vec<(f64, f64, f64)>),
    /// (x, low, high), one whisker each.
    Errors(Vec<(f64, f64, f64)>),
    Boxes(Vec<Summary>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// A slot in the fixed order of series colours.
    Series(usize),
    /// Data that is there for context.
    Quiet,
    /// The lighter step that alternates with the first series.
    Alternate,
}

#[derive(Clone, PartialEq)]
pub struct Layer {
    pub tone: Tone,
    pub mark: Mark,
}

#[derive(Clone, PartialEq)]
pub struct Rule {
    pub at: f64,
    /// Whether it runs across at a height, or up at a place along x.
    pub across: bool,
    pub label: String,
}

#[derive(Clone, PartialEq)]
pub struct Heat {
    pub rows: Vec<Vec<f64>>,
    pub row_names: Vec<String>,
    pub column_names: Vec<String>,
    pub low: f64,
    pub high: f64,
    /// Values on both sides of 0 need two hues that meet there.
    pub diverging: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Chart {
    pub interactive: bool,
    pub title: String,
    pub x: Axis,
    pub y: Axis,
    pub layers: Vec<Layer>,
    /// (name, tone), shown when there are two or more.
    pub legend: Vec<(String, Tone)>,
    pub rules: Vec<Rule>,
    /// Names beside points, most important first.
    pub names: Vec<(f64, f64, String)>,
    pub heat: Option<Heat>,
}

pub struct Plot(Chart);

impl Object for Plot {
    fn type_name(&self) -> &str {
        "Plot"
    }

    fn present(&self) -> String {
        text::render(&self.0)
    }

    fn rich(&self) -> Option<Rich> {
        Some(Rich::Chart(svg::render(&self.0)))
    }

    fn method(&self, _host: &mut dyn Host, name: &str, _args: &[Value]) -> Result<Value> {
        fail(format!("Plot has no method '{name}'"))
    }

    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Plot>().is_some_and(|o| o.0 == self.0)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Points in order about a line at zero, as an SVG.
pub fn scatter_about_zero(title: &str, x: &str, y: &str, points: Vec<(f64, f64)>) -> String {
    let chart = Chart {
        title: title.into(),
        x: Axis::of(x.into(), points.iter().map(|p| p.0)),
        y: Axis::of(y.into(), points.iter().map(|p| p.1).chain([0.0])),
        layers: vec![Layer { tone: Tone::Series(0), mark: Mark::Points(points) }],
        rules: vec![Rule { at: 0.0, across: true, label: String::new() }],
        ..Chart::default()
    };
    svg::render(&chart)
}

fn value(c: Chart) -> Value {
    Value::object(Plot(c))
}

fn chart(v: &Value) -> Result<&Chart> {
    v.downcast::<Plot>().map(|p| &p.0)
}

fn words(v: &Value) -> Result<String> {
    v.as_str().map(str::to_string)
}

fn finite(v: &Value) -> Result<f64> {
    let x = v.as_num()?;
    if x.is_finite() { Ok(x) } else { fail("a plot wants finite numbers") }
}

fn strings(v: &Value) -> Result<Vec<String>> {
    elements(v)?.iter().map(words).collect()
}

/// Equal lengths, at least one of each.
fn paired(what: &str, n: usize, other: &str, m: usize) -> Result<()> {
    if n == 0 {
        return fail(format!("there is nothing to plot, since {what} is empty"));
    }
    if n == m { Ok(()) } else { fail(format!("{what} has {n} entries and {other} has {m}")) }
}

/// Points split by group, in the order the groups first appear.
type Groups = Vec<(String, Vec<(f64, f64)>)>;

fn grouped(xs: &[f64], ys: &[f64], by: &[String]) -> Result<Groups> {
    if by.is_empty() {
        return Ok(vec![(String::new(), xs.iter().copied().zip(ys.iter().copied()).collect())]);
    }
    paired("x", xs.len(), "by", by.len())?;
    let mut out: Groups = Vec::new();
    for ((x, y), g) in xs.iter().zip(ys).zip(by) {
        match out.iter().position(|(name, _)| name == g) {
            Some(i) => out[i].1.push((*x, *y)),
            None if out.len() == MOST_GROUPS => {
                return Err(Error::new(format!("a plot tells {MOST_GROUPS} groups apart, and there are more"), 0)
                    .hint("one plot for each group, or fewer groups"))
            }
            None => out.push((g.clone(), vec![(*x, *y)])),
        }
    }
    Ok(out)
}

/// x, y, by, title, x_label, y_label
fn series(a: &[Value], mark: impl Fn(Vec<(f64, f64)>) -> Mark) -> Result<Chart> {
    let (xs, ys) = (nums(&a[0])?, nums(&a[1])?);
    paired("x", xs.len(), "y", ys.len())?;
    let groups = grouped(&xs, &ys, &strings(&a[2])?)?;
    let mut c = Chart {
        title: words(&a[3])?,
        x: Axis::of(words(&a[4])?, xs),
        y: Axis::of(words(&a[5])?, ys),
        ..Chart::default()
    };
    for (i, (name, points)) in groups.into_iter().enumerate() {
        c.legend.push((name, Tone::Series(i)));
        c.layers.push(Layer { tone: Tone::Series(i), mark: mark(points) });
    }
    Ok(c)
}

fn scatter(a: &[Value]) -> Result<Chart> {
    series(a, Mark::Points)
}

fn line(a: &[Value]) -> Result<Chart> {
    let steps = a[6].as_bool()?;
    series(a, |mut points| {
        points.sort_by(|p, q| p.0.total_cmp(&q.0));
        if !steps {
            return Mark::Line(points);
        }
        let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len() * 2);
        for (x, y) in points {
            if let Some(&(_, last)) = out.last() {
                out.push((x, last));
            }
            out.push((x, y));
        }
        Mark::Line(out)
    })
}

/// x, low, high, title, x_label, y_label
fn band(a: &[Value]) -> Result<Chart> {
    let (xs, low, high) = (nums(&a[0])?, nums(&a[1])?, nums(&a[2])?);
    paired("x", xs.len(), "low", low.len())?;
    paired("x", xs.len(), "high", high.len())?;
    let mut rows: Vec<_> = xs.iter().zip(&low).zip(&high).map(|((x, l), h)| (*x, *l, *h)).collect();
    rows.sort_by(|p, q| p.0.total_cmp(&q.0));
    Ok(Chart {
        title: words(&a[3])?,
        x: Axis::of(words(&a[4])?, xs),
        y: Axis::of(words(&a[5])?, low.into_iter().chain(high)),
        layers: vec![Layer { tone: Tone::Series(0), mark: Mark::Band(rows) }],
        ..Chart::default()
    })
}

/// xs, bins, title, x_label, y_label
fn histogram(a: &[Value]) -> Result<Chart> {
    let v = sorted(&nums(&a[0])?);
    paired("the sample", v.len(), "itself", v.len())?;
    let (low, high) = (v[0], v[v.len() - 1]);
    let bins = match &a[1] {
        Value::Missing => {
            // Freedman and Diaconis's width, or Sturges's count for a sample
            // whose middle half is one value.
            let width = 2.0 * (quantile_sorted(&v, 0.75) - quantile_sorted(&v, 0.25)) / (v.len() as f64).cbrt();
            let sturges = (v.len() as f64).log2().ceil() + 1.0;
            let count = if width > 0.0 { ((high - low) / width).ceil() } else { sturges };
            count.clamp(1.0, 100.0) as usize
        }
        n => match n.as_count("the number of bins")? {
            0 => return fail("a histogram needs at least 1 bin"),
            n if n > 1000 => return fail(format!("a histogram draws up to 1000 bins, not {n}")),
            n => n,
        },
    };
    let (start, width) = if high > low { (low, (high - low) / bins as f64) } else { (low - 0.5, 1.0) };
    let bins = if high > low { bins } else { 1 };
    let mut counts = vec![0.0; bins];
    for x in &v {
        counts[(((x - start) / width) as usize).min(bins - 1)] += 1.0;
    }
    let bars: Vec<_> = counts
        .iter()
        .enumerate()
        .map(|(i, n)| (start + i as f64 * width, start + (i + 1) as f64 * width, *n))
        .collect();
    Ok(Chart {
        title: words(&a[2])?,
        x: Axis::of(words(&a[3])?, [start, start + bins as f64 * width]),
        y: Axis::of(words(&a[4])?, counts).grounded(),
        layers: vec![Layer { tone: Tone::Series(0), mark: Mark::Bars(bars) }],
        ..Chart::default()
    })
}

/// labels, values, low, high, title, x_label, y_label
fn bar(a: &[Value]) -> Result<Chart> {
    let (labels, values) = (strings(&a[0])?, nums(&a[1])?);
    paired("labels", labels.len(), "values", values.len())?;
    let (low, high) = (nums(&a[2])?, nums(&a[3])?);
    if low.len() != high.len() {
        return fail("an interval wants both low and high");
    }
    let mut layers = vec![Layer {
        tone: Tone::Series(0),
        mark: Mark::Bars(values.iter().enumerate().map(|(i, v)| (i as f64 - 0.35, i as f64 + 0.35, *v)).collect()),
    }];
    if !low.is_empty() {
        paired("values", values.len(), "low", low.len())?;
        let rows = low.iter().zip(&high).enumerate().map(|(i, (l, h))| (i as f64, *l, *h)).collect();
        layers.push(Layer { tone: Tone::Series(0), mark: Mark::Errors(rows) });
    }
    Ok(Chart {
        title: words(&a[4])?,
        x: Axis::named(words(&a[5])?, labels),
        y: Axis::of(words(&a[6])?, values.into_iter().chain(low).chain(high)).grounded(),
        layers,
        ..Chart::default()
    })
}

/// groups, title, x_label, y_label
fn boxes(a: &[Value]) -> Result<Chart> {
    let (names, lists) = crate::stats::groups(&a[0], "a box plot")?;
    paired("the groups", names.len(), "itself", names.len())?;
    let mut summaries = Vec::new();
    for (i, (name, list)) in names.iter().zip(&lists).enumerate() {
        if list.is_empty() {
            return fail(format!("group '{name}' is empty, so it has no box"));
        }
        let v = sorted(list);
        let [q1, median, q3] = [0.25, 0.5, 0.75].map(|q| quantile_sorted(&v, q));
        // Tukey's whiskers end at the last value within 1.5 box lengths.
        let reach = 1.5 * (q3 - q1);
        let inside = |x: &&f64| **x >= q1 - reach && **x <= q3 + reach;
        summaries.push(Summary {
            at: i as f64,
            low: v.iter().find(inside).copied().unwrap_or(q1).min(q1),
            q1,
            median,
            q3,
            high: v.iter().rev().find(inside).copied().unwrap_or(q3).max(q3),
            outliers: v.iter().filter(|x| !inside(x)).copied().collect(),
        });
    }
    Ok(Chart {
        title: words(&a[1])?,
        x: Axis::named(words(&a[2])?, names),
        y: Axis::of(words(&a[3])?, lists.into_iter().flatten()),
        layers: vec![Layer { tone: Tone::Series(0), mark: Mark::Boxes(summaries) }],
        ..Chart::default()
    })
}

/// rows, row_names, column_names, title, using
fn heatmap(a: &[Value]) -> Result<Chart> {
    let Grid { rows, names } = grid_of(&a[0], &a[4], "a heatmap")?;
    let (row_names, mut column_names) = (strings(&a[1])?, strings(&a[2])?);
    if column_names.is_empty() {
        column_names = names;
    }
    if !row_names.is_empty() {
        paired("the rows", rows.len(), "row_names", row_names.len())?;
    }
    if !column_names.is_empty() {
        paired("a row", rows[0].len(), "column_names", column_names.len())?;
    }
    if rows.len() * rows[0].len() > 1_000_000 {
        return fail("a heatmap draws up to a million cells");
    }
    let all = Axis::of(String::new(), rows.iter().flatten().copied());
    let diverging = all.low < 0.0 && all.high > 0.0;
    let most = all.low.abs().max(all.high.abs());
    let (low, high) = if diverging { (-most, most) } else { (all.low, all.high) };
    Ok(Chart {
        title: words(&a[3])?,
        heat: Some(Heat { rows, row_names, column_names, low, high, diverging }),
        ..Chart::default()
    })
}

/// -log10 of p. A p that underflowed to 0 is drawn at the smallest number
/// there is, since it is at least that extreme.
fn strength(p: f64) -> f64 {
    -p.max(5e-324).log10()
}

/// The strongest few points that have a name.
fn strongest(points: impl Iterator<Item = (f64, f64, String)>, most: usize) -> Vec<(f64, f64, String)> {
    let mut v: Vec<_> = points.collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(most);
    v
}

/// effects, ps, names, alpha, cutoff, title, x_label, y_label
fn volcano(a: &[Value]) -> Result<Chart> {
    let (effects, ps, names) = (nums(&a[0])?, nums(&a[1])?, strings(&a[2])?);
    crate::stats::hypothesis::check_p_values(&ps)?;
    paired("effects", effects.len(), "ps", ps.len())?;
    if !names.is_empty() {
        paired("effects", effects.len(), "names", names.len())?;
    }
    let (alpha, cutoff) = (a[3].as_num()?, a[4].as_num()?);
    if !(alpha > 0.0 && alpha < 1.0) {
        return fail(format!("alpha lies between 0 and 1, not {alpha}"));
    }
    let heights: Vec<f64> = ps.iter().map(|p| strength(*p)).collect();
    let side = |i: usize| {
        if ps[i] > alpha || effects[i].abs() < cutoff { 2 } else if effects[i] < 0.0 { 0 } else { 1 }
    };
    let pick = |s: usize| (0..ps.len()).filter(|&i| side(i) == s).map(|i| (effects[i], heights[i])).collect::<Vec<_>>();
    let (down, up, rest) = (pick(0), pick(1), pick(2));
    let mut x = Axis::of(words(&a[6])?, effects.iter().copied());
    // Falls and rises compare by eye only when 0 is in the middle.
    let most = x.low.abs().max(x.high.abs());
    x.include(-most);
    x.include(most);
    let mut y = Axis::of(words(&a[7])?, heights.iter().copied()).grounded();
    y.include(strength(alpha));
    let mut rules = vec![Rule { at: strength(alpha), across: true, label: format!("p = {}", crate::linalg::brief(alpha)) }];
    if cutoff > 0.0 {
        rules.extend([-cutoff, cutoff].map(|at| Rule { at, across: false, label: String::new() }));
    }
    let (red, blue) = (Tone::Series(1), Tone::Series(0));
    Ok(Chart {
        interactive: false,
        title: words(&a[5])?,
        x,
        y,
        legend: vec![
            (format!("down, {}", down.len()), blue),
            (format!("up, {}", up.len()), red),
            (format!("neither, {}", rest.len()), Tone::Quiet),
        ],
        names: strongest(
            (0..names.len()).filter(|&i| side(i) != 2).map(|i| (effects[i], heights[i], names[i].clone())),
            12,
        ),
        layers: vec![
            Layer { tone: Tone::Quiet, mark: Mark::Points(rest) },
            Layer { tone: blue, mark: Mark::Points(down) },
            Layer { tone: red, mark: Mark::Points(up) },
        ],
        rules,
        heat: None,
    })
}

/// Chromosomes in the order a karyotype lists them: numbers, then X, Y and
/// the mitochondrion, then anything else by name.
fn karyotype(name: &str) -> (u32, String) {
    let bare = name.strip_prefix("chr").unwrap_or(name);
    let place = match bare {
        "X" => 1_000_000,
        "Y" => 1_000_001,
        "M" | "MT" => 1_000_002,
        _ => bare.parse().unwrap_or(2_000_000),
    };
    (place, bare.to_string())
}

/// chromosomes, positions, ps, names, threshold, title
fn manhattan(a: &[Value]) -> Result<Chart> {
    let (chromosomes, positions, ps) = (strings(&a[0])?, nums(&a[1])?, nums(&a[2])?);
    let names = strings(&a[3])?;
    let threshold = a[4].as_num()?;
    crate::stats::hypothesis::check_p_values(&ps)?;
    paired("chromosomes", chromosomes.len(), "positions", positions.len())?;
    paired("chromosomes", chromosomes.len(), "ps", ps.len())?;
    if !names.is_empty() {
        paired("chromosomes", chromosomes.len(), "names", names.len())?;
    }
    if !(threshold > 0.0 && threshold < 1.0) {
        return fail(format!("the threshold lies between 0 and 1, not {threshold}"));
    }
    let mut lengths: std::collections::BTreeMap<(u32, String), f64> = std::collections::BTreeMap::new();
    let keys: Vec<_> = chromosomes.iter().map(|c| karyotype(c)).collect();
    for (key, at) in keys.iter().zip(&positions) {
        let most = lengths.entry(key.clone()).or_insert(0.0);
        *most = most.max(*at);
    }
    let gap = lengths.values().sum::<f64>() * 0.004;
    let mut starts = std::collections::BTreeMap::new();
    let (mut start, mut marks) = (0.0, Vec::new());
    for (i, (key, length)) in lengths.iter().enumerate() {
        starts.insert(key.clone(), (start, i));
        marks.push((start + length / 2.0, key.1.clone()));
        start += length + gap;
    }
    let mut halves = [Vec::new(), Vec::new()];
    let mut named = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let (from, place) = starts[key];
        let point = (from + positions[i], strength(ps[i]));
        halves[place % 2].push(point);
        if ps[i] <= threshold && names.get(i).is_some_and(|n| !n.is_empty()) {
            named.push((point.0, point.1, names[i].clone()));
        }
    }
    let mut y = Axis::of("-log10 p".into(), ps.iter().map(|p| strength(*p))).grounded();
    y.include(strength(threshold));
    let [odd, even] = halves;
    Ok(Chart {
        title: words(&a[5])?,
        x: Axis { marks, ..Axis::of("chromosome".into(), [0.0, start - gap]) },
        y,
        layers: vec![
            Layer { tone: Tone::Series(0), mark: Mark::Points(odd) },
            Layer { tone: Tone::Alternate, mark: Mark::Points(even) },
        ],
        rules: vec![Rule { at: strength(threshold), across: true, label: format!("p = {}", crate::linalg::brief(threshold)) }],
        names: strongest(named.into_iter(), 12),
        ..Chart::default()
    })
}

/// Two charts on one pair of axes. The first keeps its title and labels.
fn over(a: &Chart, b: &Chart) -> Result<Chart> {
    if a.heat.is_some() || b.heat.is_some() {
        return fail("a heatmap shares its axes with nothing");
    }
    if a.x.categories != b.x.categories {
        return fail("the two plots have different categories along x");
    }
    let mut out = a.clone();
    for (into, from) in [(&mut out.x, &b.x), (&mut out.y, &b.y)] {
        into.include(from.low);
        into.include(from.high);
        into.grounded |= from.grounded;
        if into.label.is_empty() {
            into.label.clone_from(&from.label);
        }
    }
    // A plot with no groups adds to the picture without taking a colour, so
    // a fitted line keeps the colour of the points it was fitted to.
    let used = a.legend.iter().filter(|(name, _)| !name.is_empty()).count();
    let shift = |t: Tone| match t {
        Tone::Series(i) => Tone::Series(i + if b.legend.iter().any(|(n, _)| !n.is_empty()) { used } else { 0 }),
        other => other,
    };
    out.legend.retain(|(name, _)| !name.is_empty());
    out.legend.extend(b.legend.iter().filter(|(n, _)| !n.is_empty()).map(|(n, t)| (n.clone(), shift(*t))));
    if out.legend.len() > MOST_GROUPS {
        return fail(format!("a plot tells {MOST_GROUPS} groups apart, and these hold {}", out.legend.len()));
    }
    out.layers.extend(b.layers.iter().map(|l| Layer { tone: shift(l.tone), mark: l.mark.clone() }));
    out.rules.extend(b.rules.iter().cloned());
    out.names.extend(b.names.iter().cloned());
    Ok(out)
}

#[cfg(test)]
mod tests;
