//! Charts as SVG. Every colour sits in one style block with a second set for
//! a dark page, so the file reads in both without a script.

pub(super) mod html;

use super::{Axis, Chart, Heat, Layer, Mark, Tone};
use crate::linalg::brief;
use std::collections::HashSet;
use std::fmt::Write;

const WIDTH: f64 = 720.0;
const HEIGHT: f64 = 440.0;

/// Eight hues in an order whose neighbours stay apart under colour-blindness,
/// stepped separately for each surface.
const LIGHT: [&str; 8] = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"];
const DARK: [&str; 8] = ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"];

/// One hue from the page outwards, for a heatmap of one sign.
const SEQUENTIAL: [&str; 13] = [
    "#cce3fd", "#b6d5f8", "#9dc8f7", "#84b9f3", "#6aabf1", "#519ced", "#338ced", "#257de0", "#2370cd", "#1b64be",
    "#1757ac", "#0f4a96", "#0e3d7e",
];

/// Red and blue from the ends to a neutral middle.
const RED: (u32, u32) = (0x9c1f21, 0xec4647);
const BLUE: (u32, u32) = (0x0e3d7e, 0x338ced);

fn style(series: &[&str; 8], ink: [&str; 6]) -> String {
    let [surface, text, soft, grid, quiet, alternate] = ink;
    let mut out = format!(
        ".mp-bg{{fill:{surface}}}.mp-ink{{fill:{text}}}.mp-soft{{fill:{soft}}}.mp-grid{{stroke:{grid}}}\
         .mp-rule{{stroke:{soft}}}.mp-whisker{{stroke:{text}}}.mp-halo{{stroke:{surface}}}\
         .mp-fq{{fill:{quiet}}}.mp-lq{{stroke:{quiet}}}.mp-fa{{fill:{alternate}}}.mp-la{{stroke:{alternate}}}"
    );
    for (i, c) in series.iter().enumerate() {
        let _ = write!(out, ".mp-f{i}{{fill:{c}}}.mp-l{i}{{stroke:{c}}}");
    }
    out
}

fn mix(a: u32, b: u32, t: f64) -> u32 {
    [16, 8, 0].iter().fold(0, |out, shift| {
        let part = |c: u32| f64::from((c >> shift) & 255);
        out | (((part(a) + (part(b) - part(a)) * t).round() as u32) << shift)
    })
}

/// Thirteen steps from the lowest value to the highest.
fn heat_steps(diverging: bool, dark: bool) -> Vec<String> {
    if !diverging {
        let steps = SEQUENTIAL.iter().map(|s| s.to_string());
        // The low end recedes into whichever page it is on.
        return if dark { steps.rev().collect() } else { steps.collect() };
    }
    let middle = if dark { 0x383838 } else { 0xefefef };
    let arm = |(deep, bright): (u32, u32), i: usize| {
        let (deep, bright) = if dark { (bright, deep) } else { (deep, bright) };
        // Three steps from the neutral to the bright tone and three beyond.
        if i <= 3 { mix(middle, bright, i as f64 / 3.0) } else { mix(bright, deep, (i - 3) as f64 / 3.0) }
    };
    (0..13)
        .map(|i| format!("#{:06x}", if i < 6 { arm(BLUE, 6 - i) } else if i == 6 { middle } else { arm(RED, i - 6) }))
        .collect()
}

fn heat_style(heat: &Heat, dark: bool) -> String {
    heat_steps(heat.diverging, dark).iter().enumerate().fold(String::new(), |mut out, (i, c)| {
        let _ = write!(out, ".mp-h{i}{{fill:{c}}}");
        out
    })
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .fold(String::with_capacity(text.len()), |mut out, c| {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                c => out.push(c),
            }
            out
        })
}

/// A name short enough to sit on an axis.
fn short(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.into() } else { text.chars().take(most - 1).chain(['…']).collect() }
}

/// The width of text in a proportional sans, near enough to leave room for.
fn width_of(text: &str, size: f64) -> f64 {
    text.chars().map(|c| if "ilj.,:;'|! ".contains(c) { 0.3 } else if c.is_uppercase() || "mw%".contains(c) { 0.72 } else { 0.57 }).sum::<f64>()
        * size
}

fn tone(t: Tone) -> String {
    match t {
        Tone::Series(i) => i.to_string(),
        Tone::Quiet => "q".into(),
        Tone::Alternate => "a".into(),
    }
}

/// A tenth of a pixel is finer than any screen shows.
fn px(x: f64) -> String {
    let text = format!("{x:.1}");
    text.strip_suffix(".0").map_or(text.clone(), str::to_string)
}

struct Page {
    out: String,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    x: (f64, f64),
    y: (f64, f64),
    /// Points in the whole chart, so that every group's are one size.
    points: usize,
    /// The widest a bar may be. Bars that count neighbouring ranges touch, and
    /// bars that stand for categories stay slim.
    bar: f64,
}

impl Page {
    fn x(&self, v: f64) -> f64 {
        self.left + (v - self.x.0) / (self.x.1 - self.x.0) * (self.right - self.left)
    }

    fn y(&self, v: f64) -> f64 {
        self.bottom - (v - self.y.0) / (self.y.1 - self.y.0) * (self.bottom - self.top)
    }

    fn text(&mut self, x: f64, y: f64, class: &str, attrs: &str, text: &str) {
        let _ = write!(self.out, "<text x=\"{}\" y=\"{}\" class=\"{class}\"{attrs}>{}</text>", px(x), px(y), escape(text));
    }
}

pub fn render(chart: &Chart) -> String {
    layout(chart, true).out
}

fn layout(chart: &Chart, show_title: bool) -> Page {
    let mut page = Page {
        out: String::new(),
        left: 0.0,
        right: WIDTH - 24.0,
        top: 24.0,
        bottom: HEIGHT,
        x: (0.0, 1.0),
        y: (0.0, 1.0),
        points: chart.layers.iter().map(|l| if let Mark::Points(p) = &l.mark { p.len() } else { 0 }).sum(),
        bar: if chart.x.categories.is_empty() { f64::MAX } else { 48.0 },
    };
    let (mut light, mut dark) = (
        style(&LIGHT, ["#ffffff", "#191919", "#666666", "#e6e6e6", "#b8b8b8", "#84b9f3"]),
        style(&DARK, ["#191919", "#efefef", "#9c9c9c", "#333333", "#5c5c5c", "#1b64be"]),
    );
    if let Some(heat) = &chart.heat {
        light.push_str(&heat_style(heat, false));
        dark.push_str(&heat_style(heat, true));
    }
    let name = if chart.title.is_empty() { "chart" } else { &chart.title };
    let _ = write!(
        page.out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" width=\"{WIDTH}\" height=\"{HEIGHT}\" \
         role=\"img\" aria-label=\"{}\" font-family=\"system-ui, -apple-system, 'Segoe UI', sans-serif\" font-size=\"12\">\
         <style>{light}@media (prefers-color-scheme: dark){{{dark}}}</style>\
         <rect width=\"{WIDTH}\" height=\"{HEIGHT}\" class=\"mp-bg\"/>",
        escape(name)
    );
    if show_title && !chart.title.is_empty() {
        page.text(24.0, 34.0, "mp-ink", " font-size=\"16\" font-weight=\"600\"", &short(&chart.title, 80));
        page.top = 52.0;
    }
    match &chart.heat {
        Some(heat) => draw_heat(&mut page, heat),
        None => draw_chart(&mut page, chart),
    }
    page.out.push_str("</svg>\n");
    page
}

fn draw_chart(page: &mut Page, chart: &Chart) {
    if chart.legend.len() > 1 {
        let mut x = 24.0;
        page.top += 6.0;
        for (name, t) in &chart.legend {
            let name = short(name, 32);
            let wide = width_of(&name, 12.0) + 34.0;
            if x + wide > WIDTH - 24.0 && x > 24.0 {
                x = 24.0;
                page.top += 20.0;
            }
            let _ = write!(page.out, "<circle cx=\"{}\" cy=\"{}\" r=\"5\" class=\"mp-f{}\"/>", px(x + 5.0), px(page.top), tone(*t));
            page.text(x + 16.0, page.top + 4.0, "mp-ink", "", &name);
            x += wide;
        }
        page.top += 22.0;
    }
    if !chart.y.label.is_empty() {
        page.text(24.0, page.top + 4.0, "mp-soft", "", &chart.y.label);
        page.top += 18.0;
    }
    page.y = chart.y.span();
    page.x = chart.x.span();
    let y_ticks = chart.y.ticks(6);
    page.left = 32.0 + y_ticks.iter().map(|(_, n)| width_of(n, 12.0)).fold(0.0, f64::max);
    let x_ticks: Vec<_> = chart.x.ticks(8).into_iter().map(|(at, n)| (at, short(&n, 24))).collect();
    let slot = (page.right - page.left) / x_ticks.len().max(1) as f64;
    let widest = x_ticks.iter().map(|(_, n)| width_of(n, 12.0)).fold(0.0, f64::max);
    let slanted = !chart.x.categories.is_empty() && widest > slot - 8.0;
    let caption = if chart.x.label.is_empty() { 0.0 } else { 22.0 };
    page.bottom = HEIGHT - 34.0 - caption - if slanted { (widest * 0.64).min(120.0) } else { 0.0 };

    for (at, name) in &y_ticks {
        let y = page.y(*at);
        let _ = write!(
            page.out,
            "<path d=\"M{} {}H{}\" class=\"mp-grid\"/>",
            px(page.left), px(y), px(page.right)
        );
        page.text(page.left - 8.0, y + 4.0, "mp-soft", " text-anchor=\"end\"", name);
    }
    draw_x_ticks(page, &chart.x, &x_ticks, slot, slanted);
    if caption > 0.0 {
        page.text((page.left + page.right) / 2.0, HEIGHT - 16.0, "mp-soft", " text-anchor=\"middle\"", &chart.x.label);
    }
    // Bars and washes go under rules, and rules go under points and lines.
    let (under, above): (Vec<&Layer>, Vec<&Layer>) =
        chart.layers.iter().partition(|l| matches!(l.mark, Mark::Bars(_) | Mark::Band(_) | Mark::Boxes(_)));
    under.into_iter().for_each(|l| draw_layer(page, l));
    for rule in &chart.rules {
        let (path, x, y) = if rule.across {
            let y = page.y(rule.at);
            (format!("M{} {}H{}", px(page.left), px(y), px(page.right)), page.right, y - 5.0)
        } else {
            let x = page.x(rule.at);
            (format!("M{} {}V{}", px(x), px(page.top), px(page.bottom)), x - 5.0, page.top + 10.0)
        };
        let _ = write!(page.out, "<path d=\"{path}\" class=\"mp-rule\" stroke-width=\"1.5\" stroke-dasharray=\"6 4\"/>");
        if !rule.label.is_empty() {
            page.text(x, y, "mp-soft", " text-anchor=\"end\"", &rule.label);
        }
    }
    above.into_iter().for_each(|l| draw_layer(page, l));
    draw_names(page, &chart.names);
}

fn draw_x_ticks(page: &mut Page, axis: &Axis, ticks: &[(f64, String)], slot: f64, slanted: bool) {
    let y = page.bottom + 18.0;
    // An axis with fixed marks skips the names that would run together.
    let mut free = f64::NEG_INFINITY;
    for (i, (at, name)) in ticks.iter().enumerate() {
        let x = page.x(*at);
        if slanted {
            // Slanted names need a line's height each.
            if i % (14.0 / slot).ceil().max(1.0) as usize == 0 {
                let turn = format!(" text-anchor=\"end\" transform=\"rotate(-40 {} {})\"", px(x + 4.0), px(y - 4.0));
                page.text(x + 4.0, y - 4.0, "mp-soft", &turn, name);
            }
            continue;
        }
        let half = width_of(name, 12.0) / 2.0;
        if axis.categories.is_empty() && x - half < free {
            continue;
        }
        free = x + half + 6.0;
        page.text(x, y, "mp-soft", " text-anchor=\"middle\"", name);
    }
}

fn draw_layer(page: &mut Page, layer: &Layer) {
    let t = tone(layer.tone);
    match &layer.mark {
        Mark::Points(points) => draw_points(page, points, &t),
        Mark::Line(points) => {
            let d = path(page, points.iter().copied());
            let _ = write!(
                page.out,
                "<path d=\"{d}\" fill=\"none\" class=\"mp-l{t}\" stroke-width=\"2\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>"
            );
        }
        Mark::Band(rows) => {
            let edge = rows.iter().map(|r| (r.0, r.2)).chain(rows.iter().rev().map(|r| (r.0, r.1)));
            let d = path(page, edge);
            let _ = write!(page.out, "<path d=\"{d}Z\" class=\"mp-f{t}\" fill-opacity=\"0.16\"/>");
        }
        Mark::Bars(bars) => {
            let base = page.y(0.0);
            for (left, right, height) in bars {
                if *height == 0.0 {
                    continue;
                }
                let (a, b, y) = (page.x(*left), page.x(*right), page.y(*height));
                // Two pixels of page between neighbours, less when the bars
                // are hardly wider than that.
                let gap = ((b - a) * 0.1).min(1.0);
                let (a, b) = (a + gap, b - gap);
                let centre = (a + b) / 2.0;
                let half = ((b - a) / 2.0).min(page.bar / 2.0);
                let (a, b) = (centre - half, centre + half);
                let r = 4f64.min(half).min((base - y).abs());
                // The corner turns away from the baseline on either side of it.
                let turn = if y < base { r } else { -r };
                let _ = write!(
                    page.out,
                    "<path d=\"M{a} {base}V{v}Q{a} {y} {c} {y}H{e}Q{b} {y} {b} {v}V{base}Z\" class=\"mp-f{t}\"><title>{}</title></path>",
                    brief(*height),
                    a = px(a), b = px(b), base = px(base), y = px(y), v = px(y + turn), c = px(a + r), e = px(b - r),
                );
            }
        }
        Mark::Errors(rows) => {
            for (at, low, high) in rows {
                let (x, y0, y1) = (page.x(*at), page.y(*low), page.y(*high));
                let _ = write!(
                    page.out,
                    "<path d=\"M{x} {y0}V{y1}M{l} {y0}H{r}M{l} {y1}H{r}\" class=\"mp-whisker\" stroke-width=\"1.5\"/>",
                    x = px(x), y0 = px(y0), y1 = px(y1), l = px(x - 5.0), r = px(x + 5.0),
                );
            }
        }
        Mark::Boxes(boxes) => {
            let half = ((page.x(1.0) - page.x(0.0)) * 0.3).min(28.0);
            for b in boxes {
                let (x, q1, q3) = (page.x(b.at), page.y(b.q1), page.y(b.q3));
                let _ = write!(
                    page.out,
                    "<path d=\"M{x} {low}V{q1}M{x} {q3}V{high}\" class=\"mp-rule\" stroke-width=\"1.5\"/>\
                     <rect x=\"{l}\" y=\"{q3}\" width=\"{w}\" height=\"{h}\" rx=\"4\" class=\"mp-f{t}\" fill-opacity=\"0.35\"/>\
                     <path d=\"M{l} {m}H{r}\" class=\"mp-l{t}\" stroke-width=\"2.5\"/>",
                    x = px(x), low = px(page.y(b.low)), high = px(page.y(b.high)), q1 = px(q1), q3 = px(q3),
                    l = px(x - half), r = px(x + half), w = px(2.0 * half), h = px((q1 - q3).max(1.0)),
                    m = px(page.y(b.median)),
                );
                let outliers: Vec<_> = b.outliers.iter().map(|y| (b.at, *y)).collect();
                draw_points(page, &outliers, &t);
            }
        }
    }
}

fn path(page: &Page, points: impl Iterator<Item = (f64, f64)>) -> String {
    let mut d = String::new();
    for (i, (x, y)) in points.enumerate() {
        let _ = write!(d, "{}{} {}", if i == 0 { 'M' } else { 'L' }, px(page.x(x)), px(page.y(y)));
    }
    d
}

/// A few points each get a ring of page colour to part them. Many points are
/// one path, and those that land on the same half pixel are drawn once, which
/// keeps a scan of ten million variants to a file a browser can open.
fn draw_points(page: &mut Page, points: &[(f64, f64)], t: &str) {
    if page.points <= 500 {
        let r = if page.points <= 150 { 4.5 } else { 3.5 };
        let _ = write!(page.out, "<g class=\"mp-f{t} mp-halo\" stroke-width=\"1\">");
        for (x, y) in points {
            let _ = write!(
                page.out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{r}\"><title>{}, {}</title></circle>",
                px(page.x(*x)), px(page.y(*y)), brief(*x), brief(*y)
            );
        }
        page.out.push_str("</g>");
        return;
    }
    let size = if page.points <= 5000 { 5.0 } else { 3.5 };
    let mut seen = HashSet::new();
    let _ = write!(page.out, "<path class=\"mp-l{t}\" stroke-width=\"{size}\" stroke-linecap=\"round\" d=\"");
    for (x, y) in points {
        let spot = ((page.x(*x) * 2.0).round() as i32, (page.y(*y) * 2.0).round() as i32);
        if seen.insert(spot) {
            let _ = write!(page.out, "M{} {}h0", px(f64::from(spot.0) / 2.0), px(f64::from(spot.1) / 2.0));
        }
    }
    page.out.push_str("\"/>");
}

/// Names go to the side of their point with room, and the weaker of two that
/// would overlap is left out.
fn draw_names(page: &mut Page, names: &[(f64, f64, String)]) {
    let mut taken: Vec<(f64, f64, f64)> = Vec::new();
    for (x, y, name) in names {
        let name = short(name, 24);
        let (x, y, wide) = (page.x(*x), page.y(*y) + 4.0, width_of(&name, 11.0));
        let spot = [x + 8.0, x - 8.0 - wide].into_iter().find(|&left| {
            left >= page.left
                && left + wide <= page.right
                && !taken.iter().any(|(a, b, line)| left < *b && left + wide > *a && (y - line).abs() < 13.0)
        });
        if let Some(left) = spot {
            taken.push((left - 4.0, left + wide + 4.0, y));
            page.text(left, y, "mp-ink mp-halo", " font-size=\"11\" stroke-width=\"3\" paint-order=\"stroke\"", &name);
        }
    }
}

/// Which of the thirteen steps a value falls in.
pub fn heat_step(heat: &Heat, v: f64) -> usize {
    let width = heat.high - heat.low;
    if width <= 0.0 { 6 } else { ((v - heat.low) / width * 13.0).floor().clamp(0.0, 12.0) as usize }
}

fn draw_heat(page: &mut Page, heat: &Heat) {
    let (n, m) = (heat.rows.len() as f64, heat.rows[0].len() as f64);
    let longest = |names: &[String]| names.iter().map(|s| width_of(&short(s, 24), 12.0)).fold(0.0, f64::max);
    page.left = 24.0 + if heat.row_names.is_empty() { 0.0 } else { longest(&heat.row_names) + 8.0 };
    page.right = WIDTH - 90.0;
    let wide = (page.right - page.left) / m;
    let slanted = longest(&heat.column_names) > wide - 6.0;
    page.bottom = HEIGHT - 24.0
        - match (heat.column_names.is_empty(), slanted) {
            (true, _) => 0.0,
            (_, true) => longest(&heat.column_names) * 0.64 + 14.0,
            _ => 18.0,
        };
    let tall = (page.bottom - page.top) / n;
    let gap = if wide.min(tall) > 6.0 { 1.0 } else { 0.0 };
    let titled = n * m <= 2500.0;
    // Neighbours of one step join into a single run once cells are small.
    for (i, row) in heat.rows.iter().enumerate() {
        let y = page.top + i as f64 * tall;
        let mut j = 0;
        while j < row.len() {
            let step = heat_step(heat, row[j]);
            let mut end = j + 1;
            while gap == 0.0 && end < row.len() && heat_step(heat, row[end]) == step {
                end += 1;
            }
            // Without a gap each cell runs a little under the next, or the
            // page shows through as hairlines.
            let spare = if gap == 0.0 { 0.3 } else { -gap };
            let _ = write!(
                page.out,
                "<rect x=\"{:.2}\" y=\"{y:.2}\" width=\"{:.2}\" height=\"{:.2}\" class=\"mp-h{step}\"",
                page.left + j as f64 * wide, (end - j) as f64 * wide + spare, tall + spare
            );
            if titled {
                let _ = write!(page.out, "><title>{}</title></rect>", brief(row[j]));
            } else {
                page.out.push_str("/>");
            }
            j = end;
        }
    }
    let every = |size: f64| (13.0 / size).ceil().max(1.0) as usize;
    for (i, name) in heat.row_names.iter().enumerate().step_by(every(tall)) {
        let y = page.top + (i as f64 + 0.5) * tall + 4.0;
        page.text(page.left - 8.0, y, "mp-soft", " text-anchor=\"end\"", &short(name, 24));
    }
    for (j, name) in heat.column_names.iter().enumerate().step_by(if slanted { every(wide) } else { 1 }) {
        let (x, y) = (page.left + (j as f64 + 0.5) * wide, page.bottom + 16.0);
        let turn = if slanted {
            format!(" text-anchor=\"end\" transform=\"rotate(-40 {} {})\"", px(x + 4.0), px(y - 2.0))
        } else {
            " text-anchor=\"middle\"".into()
        };
        page.text(if slanted { x + 4.0 } else { x }, if slanted { y - 2.0 } else { y }, "mp-soft", &turn, &short(name, 24));
    }
    let (x, tall) = (WIDTH - 72.0, (page.bottom - page.top).min(220.0));
    for i in 0..13 {
        let y = page.top + tall * (12 - i) as f64 / 13.0;
        let _ = write!(page.out, "<rect x=\"{x}\" y=\"{y:.2}\" width=\"12\" height=\"{:.2}\" class=\"mp-h{i}\"/>", tall / 13.0 + 0.3);
    }
    let ends = [(heat.high, 0.0), ((heat.high + heat.low) / 2.0, 0.5), (heat.low, 1.0)];
    for (v, at) in ends {
        page.text(x + 18.0, page.top + tall * at + 8.0 - 8.0 * at, "mp-soft", "", &brief_end(v));
    }
}

fn brief_end(v: f64) -> String {
    let text = format!("{v:.2e}").parse::<f64>().map_or_else(|_| brief(v), brief);
    short(&text, 8)
}
