//! What a frontend with a page to draw on can show of a value.
//!
//! Everything here owns its data and holds no program values, so it can leave
//! the thread that ran the program.

use crate::builtins::View;
use crate::dist::{buffer, weights};
use crate::machine::Machine;
use crate::media::{encoded, media, pictured, Colour, Evidence, Kind, Media};
use crate::text;
use crate::value::{Col, DistSamples, Record};
use crate::Value;
use std::rc::Rc;
use std::sync::Arc;

/// Distinct values a numeric distribution may take before it is shown in bins.
const DISCRETE: usize = 20;
const BINS: usize = 20;
/// Rows of a table a page is sent. The count says how many there are.
const ROWS: usize = 200;
/// Values of a list a page is sent, when they are pictures or tables.
const ITEMS: usize = 24;
/// A value this short reads better on its one line.
const LINE: usize = 60;
const CELL: usize = 120;
const TEXT_LINES: usize = 200;
const TEXT_CHARS: usize = 20_000;
/// How far into a record its fields are laid out.
const DEEP: usize = 3;

#[derive(Clone, Debug)]
pub struct Shown {
    pub text: String,
    pub rich: Option<Rich>,
}

#[derive(Clone, Debug)]
pub enum Rich {
    Dist(Dist),
    Table(Table),
    /// A drawing as a whole SVG document.
    Chart(String),
    Image(Image),
    Gallery(Vec<Image>),
    Colour([u8; 4]),
    Colours(Vec<[u8; 4]>),
    /// A record's fields.
    Fields(Vec<(String, Shown)>),
    /// The first items of a list, and how many it has.
    Items(Vec<Shown>, usize),
    Slider(Slider),
    Player(Player),
}

#[derive(Clone, Debug)]
pub struct Table {
    /// Each column's name, and whether it holds numbers.
    pub columns: Vec<(String, bool)>,
    pub rows: Vec<Vec<Cell>>,
    /// How many rows there are, those left out included.
    pub total: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    Missing,
}

#[derive(Clone, Debug)]
pub struct Dist {
    pub label: Option<String>,
    pub via: Option<String>,
    pub samples: usize,
    pub effective: usize,
    /// The view the program asked for.
    pub preferred: Option<&'static str>,
    pub summary: Option<Summary>,
    pub domain: Domain,
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub mean: f64,
    pub sd: f64,
    pub min: f64,
    pub max: f64,
    /// At 5%, 25%, 50%, 75% and 95%.
    pub quantiles: [f64; 5],
}

/// What a distribution is over, with the probability of each part.
#[derive(Clone, Debug)]
pub enum Domain {
    Boolean(f64),
    Categorical(Vec<(String, f64)>),
    Discrete(Vec<(f64, f64)>),
    /// Start, end and probability.
    Continuous(Vec<(f64, f64, f64)>),
}

#[derive(Clone, Debug)]
pub struct Image {
    pub name: String,
    pub width: usize,
    pub height: usize,
    /// `image/png` or `image/jpeg`.
    pub mime: &'static str,
    pub bytes: Arc<[u8]>,
    pub regions: Vec<Region>,
}

#[derive(Clone, Debug)]
pub struct Region {
    /// Left, top, right and bottom in the image's own pixels.
    pub area: [f64; 4],
    pub label: String,
    pub evidence: Option<Evidence>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Medium {
    Audio,
    Video,
}

/// A recording, with what was found in it.
#[derive(Clone, Debug)]
pub struct Player {
    pub medium: Medium,
    pub path: std::path::PathBuf,
    pub start: f64,
    pub end: Option<f64>,
    pub clips: Vec<Span>,
    pub words: Vec<Span>,
    /// What a transcript says, which may come with no time for each word.
    pub text: Option<String>,
    pub via: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub evidence: Option<Evidence>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slider {
    pub binding: String,
    pub minimum: f64,
    pub maximum: f64,
    pub value: f64,
    pub default: f64,
    pub step: Option<f64>,
    pub label: Option<String>,
}

impl Machine {
    pub fn show(&mut self, v: &Value) -> Shown {
        self.shown_at(v, 0)
    }

    /// Where the sliders of the next run stand, by the name each is bound to.
    pub fn move_sliders(&mut self, to: impl IntoIterator<Item = (String, f64)>) {
        self.moved = to.into_iter().collect();
        self.sliders.clear();
    }

    /// The bound sliders made since `move_sliders`.
    pub fn take_sliders(&mut self) -> Vec<Slider> {
        std::mem::take(&mut self.sliders)
    }

    /// Draws every distribution inside a value.
    pub(crate) fn settle(&mut self, v: &Value) {
        self.within(v, |m| match v {
            Value::Dist(d) => drop(m.drawn(d)),
            Value::Tuple(items) => items.iter().for_each(|v| m.settle(v)),
            Value::List(l) => {
                // A list of plain numbers holds none.
                let items = match &*l.borrow() {
                    crate::value::List::Any(items) => items.clone(),
                    _ => return,
                };
                items.iter().for_each(|v| m.settle(v));
            }
            Value::Record(r) => {
                let values = r.values.borrow().clone();
                values.iter().for_each(|v| m.settle(v));
            }
            Value::Map(map) => {
                let values: Vec<Value> = map.borrow().iter().map(|(_, v)| v.clone()).collect();
                values.iter().for_each(|v| m.settle(v));
            }
            Value::Col(c) => m.settle_column(c),
            Value::Table(t) => {
                let cols = t.borrow().cols.clone();
                cols.iter().for_each(|c| m.settle_column(c));
            }
            _ => {}
        });
    }

    fn settle_column(&mut self, c: &Col) {
        if let Col::Any(items) = c {
            items.iter().for_each(|v| self.settle(v));
        }
    }

    fn shown_at(&mut self, v: &Value, depth: usize) -> Shown {
        let rich = self.within(v, |m| m.rich(v, depth)).flatten();
        let text = clipped(self.present(v));
        Shown { text, rich }
    }

    fn rich(&mut self, v: &Value, depth: usize) -> Option<Rich> {
        match v {
            Value::Dist(d) if depth < DEEP => match self.dist_parts(d) {
                Some(parts) => {
                    let named = parts.into_iter().take(ITEMS).enumerate();
                    let shown = named.map(|(i, (name, part))| {
                        let name = name.unwrap_or_else(|| i.to_string());
                        (name, self.shown_at(&Value::Dist(Rc::new(part)), depth + 1))
                    });
                    Some(Rich::Fields(shown.collect()))
                }
                None => self.rich_dist(d, None).map(Rich::Dist),
            },
            Value::Dist(d) => self.rich_dist(d, None).map(Rich::Dist),
            Value::Table(t) => {
                let t = t.borrow();
                let names = t.shape.names.iter().map(|n| n.to_string()).collect();
                Some(Rich::Table(self.table(names, &t.cols, t.len())))
            }
            Value::Col(c) => Some(Rich::Table(self.table(vec!["value".into()], std::slice::from_ref(&**c), c.len()))),
            Value::Record(r) if depth < DEEP => self.fields(r, depth),
            Value::Map(m) if !m.borrow().is_empty() && self.wide(v) => {
                let (keys, values): (Vec<Value>, Vec<Value>) =
                    m.borrow().iter().take(ROWS).map(|(k, v)| (k.0.clone(), v.clone())).unzip();
                let total = m.borrow().len();
                Some(Rich::Table(self.table(vec!["key".into(), "value".into()], &[Col::from(keys), Col::from(values)], total)))
            }
            Value::List(l) => {
                let items = match &*l.borrow() {
                    crate::value::List::Any(items) => items.clone(),
                    _ => return None,
                };
                self.list(&items, depth)
            }
            Value::Tuple(items) if depth < DEEP => self.run_of(items, depth),
            Value::Object(o) => {
                if let Some(view) = o.as_any().downcast_ref::<View>() {
                    return match &view.value {
                        Value::Dist(d) => self.rich_dist(d, Some(view.kind)).map(Rich::Dist),
                        other => self.rich(other, depth),
                    };
                }
                if let Some(c) = o.as_any().downcast_ref::<Colour>() {
                    return Some(Rich::Colour(c.0));
                }
                found(std::slice::from_ref(v)).or_else(|| o.rich())
            }
            _ => None,
        }
    }

    fn wide(&mut self, v: &Value) -> bool {
        self.pretty(v).chars().take(LINE + 1).count() > LINE
    }

    fn fields(&mut self, r: &Rc<Record>, depth: usize) -> Option<Rich> {
        let values = r.values.borrow().clone();
        if values.is_empty() || depth > 0 && !self.wide(&Value::Record(r.clone())) {
            return None;
        }
        let kept = |v: &Value| if let Value::Object(o) = v { o.rich_holder(r) } else { None };
        if let Some(rich) = values.iter().find_map(kept) {
            return Some(rich);
        }
        // What starts with an underscore is the package's own business.
        let names = r.shape.names.iter().map(|n| n.to_string());
        Some(Rich::Fields(names.zip(&values).filter(|(n, _)| !n.starts_with('_')).map(|(n, v)| (n, self.shown_at(v, depth + 1))).collect()))
    }

    fn list(&mut self, items: &[Value], depth: usize) -> Option<Rich> {
        let first = items.first()?;
        if let Value::Record(r) = first {
            let shape = r.shape.clone();
            let row = |v: &Value| match v {
                Value::Record(r) if r.shape.names == shape.names => Some(r.values.borrow().clone()),
                _ => None,
            };
            if !shape.names.is_empty() && items.iter().all(|v| row(v).is_some()) {
                let rows: Vec<Vec<Value>> = items.iter().take(ROWS).filter_map(row).collect();
                let cols: Vec<Col> =
                    (0..shape.names.len()).map(|i| Col::from(rows.iter().map(|r| r[i].clone()).collect::<Vec<_>>())).collect();
                let names = shape.names.iter().map(|n| n.to_string()).collect();
                return Some(Rich::Table(self.table(names, &cols, items.len())));
            }
        }
        let colours: Vec<[u8; 4]> = items.iter().filter_map(|v| v.downcast::<Colour>().ok().map(|c| c.0)).collect();
        if colours.len() == items.len() {
            return Some(Rich::Colours(colours));
        }
        if let Some(rich) = found(items) {
            return Some(rich);
        }
        if depth < DEEP { self.run_of(items, depth) } else { None }
    }

    /// A run of values, when any of them has more to show than text.
    fn run_of(&mut self, items: &[Value], depth: usize) -> Option<Rich> {
        let drawn = |v: &Value| matches!(v, Value::Dist(_) | Value::Table(_) | Value::Object(_));
        if !items.iter().any(drawn) {
            return None;
        }
        let shown: Vec<Shown> = items.iter().take(ITEMS).map(|v| self.shown_at(v, depth + 1)).collect();
        shown.iter().any(|s| s.rich.is_some()).then_some(Rich::Items(shown, items.len()))
    }

    fn table(&mut self, names: Vec<String>, cols: &[Col], total: usize) -> Table {
        let mut columns = Vec::new();
        let mut rows = vec![Vec::with_capacity(cols.len()); total.min(ROWS)];
        for (name, col) in names.into_iter().zip(cols) {
            let values: Vec<Value> = col.iter().take(ROWS).collect();
            let known = || values.iter().filter(|v| !matches!(v, Value::Missing));
            let numeric = known().next().is_some() && known().all(|v| matches!(v, Value::Num(_)));
            let nums: Vec<f64> = known().filter_map(|v| v.as_num().ok()).collect();
            let places = if numeric { places(&nums) } else { None };
            for (row, v) in rows.iter_mut().zip(&values) {
                row.push(match v {
                    Value::Missing => Cell::Missing,
                    Value::Num(n) if numeric => Cell::Text(match places {
                        Some(p) if n.is_finite() => format!("{n:.p$}"),
                        _ => text::general(*n, 4),
                    }),
                    Value::Str(s) => Cell::Text(cut(s.as_str())),
                    v => Cell::Text(cut(&self.pretty(v))),
                });
            }
            columns.push((name, numeric));
        }
        Table { columns, rows, total }
    }

    /// None when the evidence leaves nothing to draw.
    fn rich_dist(&mut self, d: &crate::value::Dist, preferred: Option<&'static str>) -> Option<Dist> {
        let samples = self.drawn(d);
        let column = buffer(samples.clone());
        let w = weights(d).unwrap_or_else(|| vec![1.0; column.len()]);
        let all = text::sum(w.iter().copied());
        if !(all > 0.0) {
            return None;
        }
        let (mut summary, domain) = match &samples {
            DistSamples::Bool(s) => {
                let yes = text::sum(s.iter().zip(&w).filter(|(b, _)| **b).map(|(_, w)| *w));
                (None, Domain::Boolean(yes / all))
            }
            DistSamples::Num(s) => {
                // Samples the evidence has ruled out have no place on the axis.
                let top = w.iter().copied().fold(0.0, f64::max);
                let mut kept: Vec<(f64, f64)> =
                    s.iter().copied().zip(w.iter().copied()).filter(|(x, w)| x.is_finite() && *w > top * 1e-3).collect();
                kept.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (min, max) = (kept.first()?.0, kept.last()?.0);
                let q = self.quantiles(d, &[0.05, 0.25, 0.5, 0.75, 0.95]).ok()?;
                let summary = Summary {
                    mean: self.mean(d).ok()?,
                    sd: self.sd(d).ok()?,
                    min,
                    max,
                    quantiles: q.try_into().ok()?,
                };
                (Some(summary), spread(&kept, min, max, all))
            }
            _ => {
                let mut mass: std::collections::BTreeMap<String, f64> = Default::default();
                for (v, w) in column.iter().zip(&w) {
                    let name = match &v {
                        Value::Str(s) => s.as_str().to_string(),
                        v => self.pretty(v),
                    };
                    *mass.entry(cut(&name)).or_default() += w / all;
                }
                let mut parts: Vec<(String, f64)> = mass.into_iter().collect();
                parts.sort_by(|a, b| b.1.total_cmp(&a.1));
                parts.truncate(DISCRETE);
                (None, Domain::Categorical(parts))
            }
        };
        if let Some(s) = &mut summary {
            if [s.mean, s.sd].iter().chain(&s.quantiles).any(|x| !x.is_finite()) {
                summary = None;
            }
        }
        Some(Dist {
            label: d.label.as_ref().map(|l| l.to_string()),
            via: d.via.as_ref().map(|v| v.to_string()),
            samples: column.len(),
            effective: self.ess(d).ok()?.round() as usize,
            preferred,
            summary,
            domain,
        })
    }
}

fn spread(kept: &[(f64, f64)], min: f64, max: f64, all: f64) -> Domain {
    let mut each: Vec<(f64, f64)> = Vec::new();
    for (x, w) in kept {
        if each.len() > DISCRETE {
            break;
        }
        match each.last_mut() {
            Some(last) if last.0 == *x => last.1 += w / all,
            _ => each.push((*x, w / all)),
        }
    }
    if each.len() <= DISCRETE {
        return Domain::Discrete(each);
    }
    let width = (max - min) / BINS as f64;
    let mut bins: Vec<(f64, f64, f64)> =
        (0..BINS).map(|i| (min + width * i as f64, min + width * (i + 1) as f64, 0.0)).collect();
    for (x, w) in kept {
        bins[(((x - min) / width) as usize).min(BINS - 1)].2 += w / all;
    }
    Domain::Continuous(bins)
}

/// The decimals that give a column's numbers four significant digits, or what
/// they were written with when that is fewer. None when no one count suits.
fn places(nums: &[f64]) -> Option<usize> {
    let mut most = 0;
    for x in nums.iter().filter(|x| x.is_finite() && **x != 0.0) {
        let size = x.abs();
        if !(1e-4..1e15).contains(&size) {
            return if x.fract() == 0.0 && size < 1e15 { Some(most) } else { None };
        }
        let written = text::number(*x).split_once('.').map_or(0, |(_, d)| d.len());
        let wanted = (3 - size.log10().floor() as i32).max(0) as usize;
        most = most.max(written.min(wanted));
    }
    Some(most)
}

fn cut(s: &str) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(CELL).collect();
    if chars.next().is_some() { head + "…" } else { head }
}

/// Text a page can hold, with a count of what it leaves out.
fn clipped(text: String) -> String {
    let lines = text.lines().count();
    if lines <= TEXT_LINES && text.len() <= TEXT_CHARS {
        return text;
    }
    let mut out = String::new();
    let mut kept = 0;
    for line in text.lines().take(TEXT_LINES) {
        if out.len() + line.len() > TEXT_CHARS {
            break;
        }
        out.push_str(line);
        out.push('\n');
        kept += 1;
    }
    if kept == 0 {
        let head: String = text.chars().take(TEXT_CHARS).collect();
        return head + "…";
    }
    format!("{out}... {} more lines", lines - kept)
}

/// Pictures and recordings. Claims about one file are drawn on it together,
/// which is how a reader judges a detector.
fn found(items: &[Value]) -> Option<Rich> {
    let all: Vec<Media> = items.iter().map(media).collect::<Option<_>>()?;
    let first = all.first()?;
    let kind = |k: Kind| all.iter().all(|m| m.kind == k);
    if kind(Kind::Region) {
        if let Some(whole) = pictured(items) {
            let region = |m: &Media| {
                let area = m.area.or(m.size.map(|[w, h]| [0, 0, w, h]))?;
                Some(Region { area: area.map(|n| n as f64), label: m.label.clone()?, evidence: m.evidence.clone() })
            };
            let regions = all.iter().filter_map(region).collect();
            return Some(Rich::Image(Image { regions, ..image(&whole, &media(&whole)?)? }));
        }
    }
    if all.iter().all(|m| matches!(m.kind, Kind::Image | Kind::Region)) {
        let mut images: Vec<Image> = items.iter().zip(&all).take(ITEMS).filter_map(|(v, m)| image(v, m)).collect();
        return if items.len() == 1 { images.pop().map(Rich::Image) } else { Some(Rich::Gallery(images)) };
    }
    let clips = kind(Kind::Clip) && all.iter().all(|m| m.path == first.path);
    if items.len() > 1 && !clips {
        return None;
    }
    let path = first.path.clone()?;
    let films = ["mp4", "mov", "m4v", "webm", "mkv", "avi"];
    let film = path.extension().is_some_and(|e| films.contains(&e.to_string_lossy().to_lowercase().as_str()));
    let (start, end) = first.span.filter(|_| all.len() == 1).unwrap_or((0.0, None));
    let clip = |m: &Media| {
        let (start, end) = m.span?;
        Some(Span { start, end: end.unwrap_or(start), label: m.label.clone()?, evidence: m.evidence.clone() })
    };
    let word = |w: &crate::Word| Span { start: w.start, end: w.end, label: w.word.clone(), evidence: None };
    Some(Rich::Player(Player {
        medium: if first.kind == Kind::Audio || !film { Medium::Audio } else { Medium::Video },
        path,
        start,
        end,
        clips: all.iter().filter_map(clip).collect(),
        words: first.words.iter().map(word).collect(),
        text: first.text.clone(),
        via: first.via.clone(),
    }))
}

/// None for a picture that can no longer be read.
fn image(v: &Value, of: &Media) -> Option<Image> {
    let file = encoded(v).ok()??;
    let [width, height] = of.size?;
    let (width, height) = of.area.map_or((width, height), |[x0, y0, x1, y1]| (x1 - x0, y1 - y0));
    Some(Image { name: of.name.clone(), width, height, mime: file.mime, bytes: file.bytes.into(), regions: vec![] })
}
