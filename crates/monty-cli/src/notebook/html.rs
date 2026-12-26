//! Outputs and prose as HTML that reads with scripts off. The page and the
//! exported file show the same markup.

use super::book::Output;
use super::bundle::{colour, luma, picture, recording, sure, Urls};
use super::document::hex;
use super::typst;
use crate::repl::SOFT_KEYWORDS;
use monty_check::builtins::NAMES;
use monty_syntax::lexer::{opens_raw, raw_end, KEYWORDS};
use monty_vm::text::general;
use monty_vm::{Cell, Dist, Domain, Event, Image, Medium, Player, Rich, Shown, Slider, Status, Summary, Table};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Page<'a> {
    pub urls: Urls<'a>,
    /// Whether a reader can move a slider.
    pub live: bool,
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A name no other element of any page has.
fn unique() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("v{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn percent(p: f64) -> String {
    format!("{:.1}%", p * 100.0)
}

impl Page<'_> {
    pub fn output(&self, output: &Output) -> String {
        match output {
            Output::Printed(text) => format!("<pre class=\"printed\">{}</pre>", escape(text)),
            Output::Value(shown) => self.shown(shown),
        }
    }

    fn shown(&self, shown: &Shown) -> String {
        match &shown.rich {
            None => match row(&shown.text) {
                Some((text, _)) => format!("<pre>{}</pre>", escape(&text)),
                None => format!("<pre>{}</pre>", escape(&shown.text)),
            },
            Some(Rich::Dist(d)) => dist(d),
            Some(Rich::Table(t)) => table(t),
            Some(Rich::Chart(svg)) => chart(svg),
            Some(Rich::Image(i)) => self.image(i),
            Some(Rich::Gallery(images)) => {
                format!("<div class=\"gallery\">{}</div>", images.iter().map(|i| self.image(i)).collect::<String>())
            }
            Some(Rich::Colour(c)) => format!(
                "<div class=\"colour\">{}<code>{}</code><small>luma {}</small></div>",
                swatch(*c),
                colour(*c),
                luma(*c)
            ),
            Some(Rich::Colours(cs)) => {
                format!("<div class=\"colours\">{}</div>", cs.iter().map(|c| swatch(*c)).collect::<String>())
            }
            Some(Rich::Fields(fields)) => {
                let one = |(name, s): &(String, Shown)| {
                    let wide = if s.rich.is_some() || s.text.contains('\n') { " class=\"wide\"" } else { "" };
                    let mut body = self.shown(s);
                    // A model's residuals should not push its other results
                    // off the page.
                    if let (None, Some((_, count))) = (&s.rich, row(&s.text)) {
                        body = format!("<details><summary>{count} values</summary>{body}</details>");
                    }
                    format!("<dt{wide}>{}</dt><dd{wide}>{body}</dd>", escape(name))
                };
                format!("<dl class=\"fields\">{}</dl>", fields.iter().map(one).collect::<String>())
            }
            Some(Rich::Items(items, total)) => {
                let more = if *total > items.len() { format!("<p class=\"count\">{} more</p>", total - items.len()) } else { String::new() };
                format!("<div class=\"items\">{}{more}</div>", items.iter().map(|s| self.shown(s)).collect::<String>())
            }
            Some(Rich::Slider(s)) => self.slider(s),
            Some(Rich::Player(p)) => self.player(p),
        }
    }

    fn image(&self, i: &Image) -> String {
        let (w, h) = (i.width.max(1) as f64, i.height.max(1) as f64);
        // One pixel of a tiny picture is worth seeing.
        let grain = if i.width.max(i.height) <= 64 { " grain" } else { "" };
        let shown = if grain.is_empty() { (w * (TALLEST / h).min(1.0)).round() } else { w * (256.0 / w.max(h)).floor() };
        let mut out = format!(
            "<figure class=\"image{grain}\" style=\"width:{shown}px\"><img src=\"{}\" width=\"{w}\" height=\"{h}\" alt=\"{}\">",
            escape(&(self.urls)(&picture(i))),
            escape(&i.name)
        );
        for r in &i.regions {
            let [x0, y0, x1, y1] = r.area;
            let _ = write!(
                out,
                "<span class=\"region\" style=\"left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%\"><b>{}{}</b></span>",
                x0 / w * 100.0,
                y0 / h * 100.0,
                (x1 - x0) / w * 100.0,
                (y1 - y0) / h * 100.0,
                escape(&r.label),
                sure(&r.evidence)
            );
        }
        out + "</figure>"
    }

    fn player(&self, p: &Player) -> String {
        let tag = if p.medium == Medium::Audio { "audio" } else { "video" };
        // A media fragment keeps to the part without a script.
        let part = match p.end {
            Some(end) => format!("#t={},{end}", p.start),
            None if p.start > 0.0 => format!("#t={}", p.start),
            None => String::new(),
        };
        let mut out = format!(
            "<section class=\"media\"><{tag} controls preload=\"metadata\" src=\"{}{part}\"></{tag}>",
            escape(&(self.urls)(&recording(p)))
        );
        if !p.clips.is_empty() {
            out += "<div class=\"clips\">";
            for c in &p.clips {
                let said = format!("{} {:.1}s to {:.1}s{}", escape(&c.label), c.start, c.end, sure(&c.evidence));
                let _ = match self.live {
                    true => write!(out, "<button data-seek=\"{}\">{said}</button>", c.start),
                    false => write!(out, "<span>{said}</span>"),
                };
            }
            out += "</div>";
        }
        if let Some(text) = p.text.as_ref().filter(|_| !self.live || p.words.is_empty()) {
            let _ = write!(out, "<p class=\"words\">{}</p>", escape(text));
        } else if !p.words.is_empty() {
            out += "<p class=\"words\">";
            for w in &p.words {
                let _ = write!(out, "<span data-seek=\"{}\" data-until=\"{}\">{}</span> ", w.start, w.end, escape(&w.label));
            }
            out += "</p>";
        }
        if let Some(via) = &p.via {
            let _ = write!(out, "<footer>via {}</footer>", escape(via));
        }
        out + "</section>"
    }

    fn slider(&self, s: &Slider) -> String {
        let label = escape(s.label.as_deref().unwrap_or(&s.binding));
        let value = monty_vm::text::number(s.value);
        if !self.live {
            return format!("<p class=\"input\"><span>{label}</span><output>{value}</output></p>");
        }
        let step = s.step.map_or("any".into(), |s| s.to_string());
        format!(
            "<label class=\"input\"><span>{label}</span><input type=\"range\" min=\"{}\" max=\"{}\" step=\"{step}\" value=\"{}\" \
             data-binding=\"{}\" data-default=\"{}\"><output>{value}</output></label>",
            s.minimum,
            s.maximum,
            s.value,
            escape(&s.binding),
            s.default
        )
    }
}

/// A list of plain values printed one to a line, run on instead, and how many
/// it has.
fn row(text: &str) -> Option<(String, usize)> {
    let items: Vec<&str> = text.strip_prefix("[\n")?.strip_suffix("\n]")?.lines().map(str::trim).collect();
    let plain = |i: &&str| i.ends_with(',') && !i.contains(['{', '[', '(']);
    let whole = items.join(" ");
    items.iter().all(plain).then(|| (format!("[{}]", whole.trim_end_matches(',')), items.len()))
}

/// The models a cell asked, for a reader who wants to know what answered.
pub fn provenance(events: &[Event]) -> String {
    if events.is_empty() {
        return String::new();
    }
    let mut lines: Vec<(String, usize)> = Vec::new();
    for e in events {
        let cached = if e.status == Status::Cached { ", cached" } else { "" };
        let line = format!("{} by {}{cached}", e.operation, e.model);
        match lines.iter_mut().find(|(l, _)| *l == line) {
            Some((_, n)) => *n += 1,
            None => lines.push((line, 1)),
        }
    }
    let one = |(line, n): &(String, usize)| {
        let times = if *n > 1 { format!(", {n} times") } else { String::new() };
        format!("<span>{}{times}</span>", escape(line))
    };
    format!("<p class=\"provenance\">{}</p>", lines.iter().map(one).collect::<String>())
}

fn swatch(c: [u8; 4]) -> String {
    let name = colour(c);
    format!("<span class=\"swatch\" style=\"background:{name}\" title=\"{name}\"></span>")
}

fn table(t: &Table) -> String {
    let mut out = String::from("<div class=\"table\"><table><thead><tr>");
    let class = |numeric: bool| if numeric { " class=\"n\"" } else { "" };
    for (name, numeric) in &t.columns {
        let _ = write!(out, "<th{}>{}</th>", class(*numeric), escape(name));
    }
    out += "</tr></thead><tbody>";
    for row in &t.rows {
        out += "<tr>";
        for (cell, (_, numeric)) in row.iter().zip(&t.columns) {
            let _ = match cell {
                Cell::Text(text) => write!(out, "<td{}>{}</td>", class(*numeric), escape(text)),
                Cell::Missing => write!(out, "<td class=\"gone{}\">missing</td>", if *numeric { " n" } else { "" }),
            };
        }
        out += "</tr>";
    }
    out += "</tbody></table></div>";
    if t.total > t.rows.len() {
        let _ = write!(out, "<p class=\"count\">{} of {} rows</p>", t.rows.len(), t.total);
    } else if t.total > 10 {
        let _ = write!(out, "<p class=\"count\">{} rows</p>", t.total);
    }
    out
}

/// A chart inside a page. Every chart names its colours alike, and a heatmap's
/// mean something else in the next, so each gets names of its own.
fn chart(svg: &str) -> String {
    let own = format!("c{}-", &hex(&Sha256::digest(svg.as_bytes()))[..10]);
    let Some((head, rest)) = svg.split_once("<style>") else { return format!("<div class=\"chart\">{svg}</div>") };
    let Some((style, body)) = rest.split_once("</style>") else { return format!("<div class=\"chart\">{svg}</div>") };
    format!(
        "<div class=\"chart\">{head}<style>{}</style>{}</div>",
        style.replace(".mp-", &format!(".{own}")),
        body.replace("class=\"mp-", &format!("class=\"{own}"))
    )
}

fn dist(d: &Dist) -> String {
    let mut out = String::from("<section class=\"distribution\">");
    if d.label.is_some() || d.via.is_some() {
        let via = d.via.iter().map(|v| format!("<small>via {}</small>", escape(v)));
        let title: Vec<String> = d.label.iter().map(|l| escape(l)).chain(via).collect();
        let _ = write!(out, "<header>{}</header>", title.join(" "));
    }
    let mut views: Vec<(&str, &str, String)> = Vec::new();
    if let Some(s) = &d.summary {
        let g = |v: f64| general(v, 4);
        let _ = write!(
            out,
            "<div class=\"summary\"><span>mean <b>{}</b></span><span>sd <b>{}</b></span><span>median <b>{}</b></span>\
             <span>90% <b>{}</b> to <b>{}</b></span></div>",
            g(s.mean),
            g(s.sd),
            g(s.quantiles[2]),
            g(s.quantiles[0]),
            g(s.quantiles[4])
        );
    }
    match &d.domain {
        Domain::Boolean(p) => views.push(("histogram", "Histogram", bars(&[("false".into(), 1.0 - p), ("true".into(), *p)]))),
        Domain::Categorical(parts) => views.push(("histogram", "Histogram", bars(parts))),
        Domain::Discrete(parts) => {
            let named: Vec<(String, f64)> = parts.iter().map(|(v, p)| (monty_vm::text::number(*v), *p)).collect();
            views.push(("histogram", "Histogram", bars(&named)));
        }
        Domain::Continuous(bins) => {
            views.push(("histogram", "Histogram", histogram(bins)));
            if let Some(s) = &d.summary {
                views.push(("boxplot", "Box plot", box_plot(s)));
            }
            views.push(("density", "Density", density(bins)));
        }
    }
    let chosen = d.preferred.filter(|p| views.iter().any(|(k, ..)| k == p)).unwrap_or("histogram");
    if views.len() > 1 {
        // Radio buttons switch the view with no script.
        let group = unique();
        out += "<div class=\"views\">";
        for (kind, name, _) in &views {
            let on = if *kind == chosen { " checked" } else { "" };
            let _ = write!(out, "<label><input type=\"radio\" name=\"{group}\" value=\"{kind}\"{on}>{name}</label>");
        }
        out += "</div>";
    }
    for (kind, _, body) in &views {
        let _ = write!(out, "<div class=\"view {kind}\">{body}</div>");
    }
    let few = if d.effective < d.samples { format!(", worth {}", d.effective) } else { String::new() };
    let _ = write!(out, "<footer>{} samples{few}</footer></section>", d.samples);
    out
}

fn bars(parts: &[(String, f64)]) -> String {
    let top = parts.iter().map(|p| p.1).fold(1e-9, f64::max);
    let one = |(name, p): &(String, f64)| {
        format!("<div class=\"bar\"><span>{}</span><i style=\"--w:{:.4}\"></i><b>{}</b></div>", escape(name), p / top, percent(*p))
    };
    parts.iter().map(one).collect()
}

/// A picture leaves room on the screen for the cell that made it.
const TALLEST: f64 = 600.0;
const WIDE: f64 = 640.0;
const TALL: f64 = 180.0;

fn axis(low: f64, high: f64) -> String {
    // Round numbers, about five of them.
    let raw = (high - low) / 5.0;
    let size = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * size).find(|s| *s >= raw).unwrap_or(raw);
    let mut out = format!("<path class=\"axis\" d=\"M0 {TALL}H{WIDE}\"/>");
    let first = (low / step).ceil();
    for i in 0..12 {
        let at = (first + f64::from(i)) * step;
        if at.is_nan() || at > high || !step.is_normal() {
            break;
        }
        let x = (at - low) / (high - low) * WIDE;
        let anchor = if x < 16.0 { "start" } else if x > WIDE - 16.0 { "end" } else { "middle" };
        let _ = write!(out, "<text x=\"{x:.1}\" y=\"{}\" text-anchor=\"{anchor}\">{}</text>", TALL + 17.0, general(at, 6));
    }
    out
}

fn drawing(name: &str, low: f64, high: f64, body: &str) -> String {
    format!(
        "<svg viewBox=\"0 0 {WIDE} {}\" role=\"img\" aria-label=\"{name}\">{body}{}</svg>",
        TALL + 22.0,
        axis(low, high)
    )
}

fn histogram(bins: &[(f64, f64, f64)]) -> String {
    let (Some(first), Some(last)) = (bins.first(), bins.last()) else { return String::new() };
    let top = bins.iter().map(|b| b.2).fold(1e-9, f64::max);
    let wide = WIDE / bins.len() as f64;
    let mut body = String::new();
    for (i, (a, b, p)) in bins.iter().enumerate() {
        let tall = p / top * (TALL - 4.0);
        let _ = write!(
            body,
            "<rect class=\"fill\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{tall:.1}\"><title>{} to {}: {}</title></rect>",
            i as f64 * wide + 1.0,
            TALL - tall,
            wide - 2.0,
            general(*a, 4),
            general(*b, 4),
            percent(*p)
        );
    }
    drawing("Histogram", first.0, last.1, &body)
}

fn density(bins: &[(f64, f64, f64)]) -> String {
    let (Some(first), Some(last)) = (bins.first(), bins.last()) else { return String::new() };
    let top = bins.iter().map(|b| b.2).fold(1e-9, f64::max);
    let wide = WIDE / bins.len() as f64;
    let points: Vec<(f64, f64)> =
        bins.iter().enumerate().map(|(i, b)| ((i as f64 + 0.5) * wide, TALL - b.2 / top * (TALL - 4.0))).collect();
    let slopes: Vec<f64> = points.windows(2).map(|p| (p[1].1 - p[0].1) / wide).collect();
    // The harmonic mean of the slopes on each side, or level at a turn, which
    // is what stops a curve passing the counts it joins (Fritsch and Butland).
    let tangent = |i: usize| match (i.checked_sub(1).and_then(|j| slopes.get(j)), slopes.get(i)) {
        (Some(a), Some(b)) if a * b > 0.0 => 2.0 * a * b / (a + b),
        (None, Some(s)) | (Some(s), None) => *s,
        _ => 0.0,
    };
    let mut line = format!("M{:.1} {:.1}", points[0].0, points[0].1);
    let third = wide / 3.0;
    for (i, pair) in points.windows(2).enumerate() {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let (a, b) = (y0 + tangent(i) * third, y1 - tangent(i + 1) * third);
        let _ = write!(line, "C{:.1} {a:.1} {:.1} {b:.1} {x1:.1} {y1:.1}", x0 + third, x1 - third);
    }
    let (from, to) = (points[0].0, points[points.len() - 1].0);
    let body = format!("<path class=\"wash\" d=\"{line}L{to:.1} {TALL}L{from:.1} {TALL}Z\"/><path class=\"line\" d=\"{line}\"/>");
    drawing("Density", first.0, last.1, &body)
}

fn box_plot(s: &Summary) -> String {
    let span = if s.max > s.min { s.max - s.min } else { 1.0 };
    let x = |v: f64| ((v - s.min) / span * (WIDE - 4.0)).clamp(0.0, WIDE - 4.0) + 2.0;
    let [_, a, m, b, _] = s.quantiles;
    let mid = TALL / 2.0;
    let body = format!(
        "<path class=\"whisker\" d=\"M{:.1} {mid}H{:.1}M{:.1} {mid}H{:.1}M{0:.1} {}v28M{3:.1} {4}v28\"/>\
         <rect class=\"box\" x=\"{1:.1}\" y=\"{}\" width=\"{:.1}\" height=\"64\"/><path class=\"median\" d=\"M{:.1} {5}v64\"/>",
        x(s.min),
        x(a),
        x(b),
        x(s.max),
        mid - 14.0,
        mid - 32.0,
        x(b) - x(a),
        x(m)
    );
    drawing("Box plot", s.min, s.max, &body)
}

/// Source with its words marked, as the page's editor marks them.
pub fn highlight(source: &str) -> String {
    let text: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len() * 2);
    let mut put = |class: &str, from: usize, to: usize| {
        let piece = escape(&text[from..to].iter().collect::<String>());
        if class.is_empty() {
            out.push_str(&piece);
        } else {
            let _ = write!(out, "<span class=\"tk-{class}\">{piece}</span>");
        }
    };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < text.len() {
        let from = i;
        let until = |i: usize, stop: &dyn Fn(char) -> bool| (i..text.len()).find(|j| stop(text[*j])).unwrap_or(text.len());
        match text[i] {
            '#' => {
                i = until(i, &|c| c == '\n');
                put("comment", from, i);
            }
            '"' if opens_raw(&text, i) => {
                i = raw_end(&text, i).unwrap_or(text.len());
                put("string", from, i);
            }
            '"' => {
                i += 1;
                while i < text.len() && text[i] != '"' {
                    i = match (text[i], text.get(i + 1)) {
                        ('\\', _) => i + 2,
                        // Code inside a string may hold strings of its own.
                        ('$', Some('{')) => until(i, &|c| c == '}') + 1,
                        _ => i + 1,
                    };
                }
                i = (i + 1).min(text.len());
                put("string", from, i);
            }
            c if c.is_ascii_digit() => {
                i = until(i, &|c| !word(c) && c != '.');
                put("number", from, i);
            }
            c if word(c) => {
                i = until(i, &|c| !word(c));
                let name: String = text[from..i].iter().collect();
                let field = from > 0 && text[from - 1] == '.';
                let class = match name.as_str() {
                    _ if field => "",
                    n if KEYWORDS.contains(&n) || SOFT_KEYWORDS.contains(&n) => "keyword",
                    n if NAMES.contains(&n) || TYPES.contains(&n) => "builtin",
                    _ => "",
                };
                put(class, from, i);
            }
            _ => {
                i += 1;
                put("", from, i);
            }
        }
    }
    out
}

pub const TYPES: &[&str] =
    &["num", "str", "bool", "dur", "nil", "Json", "Dist", "Table", "Column", "Map", "Set", "Stream", "Image", "Audio", "Video", "Colour"];

/// Prose. What it leaves out of Markdown it shows as written.
pub fn markdown(source: &str) -> String {
    let mut out = String::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut list: Vec<(bool, String)> = Vec::new();
    fn flush(out: &mut String, paragraph: &mut Vec<&str>, list: &mut Vec<(bool, String)>) {
        if !paragraph.is_empty() {
            let _ = write!(out, "<p>{}</p>", inline(&paragraph.join(" ")));
            paragraph.clear();
        }
        if let Some((numbered, _)) = list.first() {
            let tag = if *numbered { "ol" } else { "ul" };
            let items: String = list.iter().map(|(_, i)| format!("<li>{}</li>", inline(i))).collect();
            let _ = write!(out, "<{tag}>{items}</{tag}>");
            list.clear();
        }
    }
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        let level = line.chars().take_while(|c| *c == '#').count();
        let heading = (1..=3).contains(&level).then(|| line[level..].strip_prefix(' ')).flatten();
        let bullet = line.strip_prefix("- ").or(line.strip_prefix("* "));
        let number = line.split_once(". ").filter(|(n, _)| !n.is_empty() && n.len() < 4 && n.bytes().all(|b| b.is_ascii_digit()));
        if let Some(language) = line.strip_prefix("```") {
            flush(&mut out, &mut paragraph, &mut list);
            let code: Vec<&str> = lines.by_ref().take_while(|l| !l.starts_with("```")).collect();
            let code = code.join("\n");
            let monty = matches!(language.trim(), "" | "monty" | "mt");
            let _ = write!(out, "<pre class=\"code\">{}</pre>", if monty { highlight(&code) } else { escape(&code) });
        } else if let Some(text) = heading {
            flush(&mut out, &mut paragraph, &mut list);
            let _ = write!(out, "<h{level}>{}</h{level}>", inline(text));
        } else if let Some(item) = bullet.or(number.map(|(_, i)| i)) {
            let numbered = bullet.is_none();
            if !paragraph.is_empty() || list.first().is_some_and(|(n, _)| *n != numbered) {
                flush(&mut out, &mut paragraph, &mut list);
            }
            list.push((numbered, item.to_string()));
        } else if line.trim().is_empty() {
            flush(&mut out, &mut paragraph, &mut list);
        } else if let (Some((_, item)), true) = (list.last_mut(), line.starts_with("  ")) {
            item.push(' ');
            item.push_str(line.trim());
        } else {
            if !list.is_empty() {
                flush(&mut out, &mut paragraph, &mut list);
            }
            paragraph.push(line);
        }
    }
    flush(&mut out, &mut paragraph, &mut list);
    out
}

fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let cut = |open: &str, close: &str| {
            let body = rest.strip_prefix(open)?;
            let end = body.find(close).filter(|e| *e > 0)?;
            Some((&body[..end], &body[end + close.len()..]))
        };
        let found = match c {
            '`' => cut("`", "`").map(|(body, after)| (format!("<code>{}</code>", escape(body)), after)),
            '$' => cut("$$", "$$").map(|(b, a)| (maths(b, true), a)).or_else(|| {
                // A price is not a formula, so one opens and closes on a
                // letter, as Typst has it.
                let (body, after) = cut("$", "$")?;
                let tight = !body.starts_with(' ') && !body.ends_with(' ') && !after.starts_with(|c: char| c.is_ascii_digit());
                tight.then(|| (maths(body, false), after))
            }),
            '^' => note(rest).map(|(body, after)| {
                (format!("<span class=\"sidenote-ref\"></span><span class=\"sidenote\">{}</span>", inline(body)), after)
            }),
            '[' => link(rest),
            '*' => cut("**", "**")
                .map(|(b, a)| (format!("<strong>{}</strong>", inline(b)), a))
                .or_else(|| cut("*", "*").filter(|(b, _)| !b.starts_with(' ')).map(|(b, a)| (format!("<em>{}</em>", inline(b)), a))),
            _ => None,
        };
        if let Some((html, after)) = found {
            out += &html;
            rest = after;
            continue;
        }
        out += &escape(c.encode_utf8(&mut [0; 4]));
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// `^[a note]`, which may hold a link.
fn note(text: &str) -> Option<(&str, &str)> {
    let body = text.strip_prefix("^[")?;
    let mut depth = 0;
    for (i, c) in body.char_indices() {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => return Some((&body[..i], &body[i + 1..])),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn link(text: &str) -> Option<(String, &str)> {
    let (label, rest) = text.strip_prefix('[')?.split_once("](")?;
    let (to, after) = rest.split_once(')')?;
    // A script in a link would run as the page.
    let scheme = to.split(['/', '?', '#']).next().and_then(|s| s.split_once(':')).map(|(s, _)| s.to_ascii_lowercase());
    let safe = scheme.is_none_or(|s| ["http", "https", "mailto"].contains(&s.as_str()));
    if label.contains(']') || to.contains(char::is_whitespace) || !safe {
        return None;
    }
    Some((format!("<a href=\"{}\" rel=\"noreferrer\">{}</a>", escape(to), inline(label)), after))
}

fn maths(source: &str, display: bool) -> String {
    let class = if display { "math display" } else { "math" };
    match typst::svg(source.trim(), display) {
        Some(svg) => format!("<span class=\"{class}\" role=\"img\" aria-label=\"{}\">{svg}</span>", escape(source.trim())),
        None => {
            let mark = if display { "$$" } else { "$" };
            format!("<code class=\"{class} source\">{mark}{}{mark}</code>", escape(source))
        }
    }
}

/// Each heading of a text cell that belongs in the contents.
pub fn headings(source: &str) -> Vec<(usize, String)> {
    let mut code = false;
    let mut out = Vec::new();
    for line in source.lines() {
        code ^= line.starts_with("```");
        let level = line.chars().take_while(|c| *c == '#').count();
        if let (false, 1..=2, Some(text)) = (code, level, line.get(level..).and_then(|l| l.strip_prefix(' '))) {
            out.push((level, text.replace(['`', '*'], "")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_is_escaped_and_links_are_plain() {
        assert_eq!(markdown("# A <b>\n\nOne *two* **three** `x < y`."), "<h1>A &lt;b&gt;</h1><p>One <em>two</em> <strong>three</strong> <code>x &lt; y</code>.</p>");
        assert_eq!(markdown("[a](https://b.c/d)"), "<p><a href=\"https://b.c/d\" rel=\"noreferrer\">a</a></p>");
        assert_eq!(markdown("[a](javascript:alert)"), "<p>[a](javascript:alert)</p>");
        assert_eq!(markdown("[a](JavaScript:alert)"), "<p>[a](JavaScript:alert)</p>");
        assert_eq!(markdown("- a\n- b\n  c\n\n1. d\n2. e"), "<ul><li>a</li><li>b c</li></ul><ol><li>d</li><li>e</li></ol>");
        assert_eq!(markdown("It cost $5 and then $6."), "<p>It cost $5 and then $6.</p>");
        assert_eq!(markdown("a^[see [b](c)] d"), "<p>a<span class=\"sidenote-ref\"></span><span class=\"sidenote\">see <a href=\"c\" rel=\"noreferrer\">b</a></span> d</p>");
        assert_eq!(markdown("```\n# x <\n```"), "<pre class=\"code\"><span class=\"tk-comment\"># x &lt;</span></pre>");
    }

    #[test]
    fn code_keeps_its_text_whatever_is_in_it() {
        let plain = |html: &str| {
            let mut out = String::new();
            let mut inside = false;
            for c in html.chars() {
                match c {
                    '<' => inside = true,
                    '>' => inside = false,
                    c if !inside => out.push(c),
                    _ => {}
                }
            }
            out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
        };
        for source in ["let x = \"a ${b} \\\" c\" # 'd'", "\"open", "\"\\", "1.5e3 <= é & xs.len()", "", "\"\"\"a \"b\" # \\\"\"\"\"", "\"\"\"open \""] {
            assert_eq!(plain(&highlight(source)), source);
        }
        assert!(highlight("\"\"\"a \"b\" # let\"\"\" let").ends_with("</span> <span class=\"tk-keyword\">let</span>"));
        assert!(highlight("let len = 1").starts_with("<span class=\"tk-keyword\">let</span>"));
    }

    #[test]
    fn a_long_list_runs_on() {
        assert_eq!(row("[\n  1,\n  2.5,\n]"), Some(("[1, 2.5]".into(), 2)));
        assert_eq!(row("[\n  {a: 1},\n]"), None);
        assert_eq!(row("[1, 2]"), None);
    }

    #[test]
    fn two_charts_do_not_share_colours() {
        let svg = |c: &str| format!("<svg><style>.mp-h0{{fill:{c}}}</style><rect class=\"mp-h0\"/><text>class=.mp-h0</text></svg>");
        let (a, b) = (chart(&svg("red")), chart(&svg("blue")));
        assert!(!a.contains("class=\"mp-") && a.contains("<text>class=.mp-h0</text>"));
        assert_ne!(a.split("fill").next(), b.split("fill").next());
    }

    #[test]
    fn a_formula_sits_on_its_line_or_shows_its_source() {
        let html = markdown("where $x_i$ is");
        assert!(html.contains("vertical-align") && html.contains("currentColor") || html.contains("$x_i$"), "{html}");
        assert!(markdown("$nosuchname < 1$").contains("$nosuchname &lt; 1$"));
    }
}
