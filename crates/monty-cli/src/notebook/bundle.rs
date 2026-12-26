//! An output as data, by MIME type, for a frontend that draws its own.

use super::book::Output;
use super::document::hex;
use monty_vm::{Cell, Dist, Domain, Event, Evidence, Image, Medium, Player, Rich, Shown, Slider, Span, Status, Table};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

/// Bytes a page fetches by themselves.
#[derive(Clone)]
pub enum Artifact {
    Bytes(Arc<[u8]>, &'static str),
    File(PathBuf, &'static str),
}

impl Artifact {
    pub fn mime(&self) -> &'static str {
        match self {
            Artifact::Bytes(_, mime) | Artifact::File(_, mime) => mime,
        }
    }

    /// A name that says nothing of where the bytes are.
    pub fn token(&self) -> String {
        let hash = match self {
            Artifact::Bytes(bytes, _) => Sha256::digest(bytes),
            Artifact::File(path, mime) => Sha256::digest(format!("{}\0{mime}", path.display())),
        };
        hex(&hash[..12])
    }
}

/// Where a page finds an artifact.
pub type Urls<'a> = &'a dyn Fn(&Artifact) -> String;

pub fn picture(image: &Image) -> Artifact {
    Artifact::Bytes(image.bytes.clone(), image.mime)
}

pub fn recording(player: &Player) -> Artifact {
    let ending = player.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mime = match (ending.as_str(), player.medium) {
        ("mp3", _) => "audio/mpeg",
        ("m4a" | "aac", _) => "audio/mp4",
        ("flac", _) => "audio/flac",
        ("ogg" | "opus", _) => "audio/ogg",
        ("webm", Medium::Video) => "video/webm",
        ("webm", Medium::Audio) => "audio/webm",
        ("mov", Medium::Video) => "video/quicktime",
        (_, Medium::Audio) => "audio/wav",
        (_, Medium::Video) => "video/mp4",
    };
    Artifact::File(player.path.clone(), mime)
}

/// Every artifact an output's page would ask for.
pub fn artifacts(output: &Output) -> Vec<Artifact> {
    fn walk(shown: &Shown, out: &mut Vec<Artifact>) {
        match &shown.rich {
            Some(Rich::Image(i)) => out.push(picture(i)),
            Some(Rich::Gallery(images)) => out.extend(images.iter().map(picture)),
            Some(Rich::Player(p)) => out.push(recording(p)),
            Some(Rich::Fields(fields)) => fields.iter().for_each(|(_, s)| walk(s, out)),
            Some(Rich::Items(items, _)) => items.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Output::Value(shown) = output {
        walk(shown, &mut out);
    }
    out
}

pub fn bundle(output: &Output, urls: Urls) -> Value {
    match output {
        Output::Printed(text) => json!({"data": {"text/plain": text}, "metadata": {"stream": "stdout"}}),
        Output::Value(shown) => json!({"data": data(shown, urls), "metadata": {}}),
    }
}

fn data(shown: &Shown, urls: Urls) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("text/plain".into(), json!(shown.text));
    if let Some(rich) = &shown.rich {
        let (kind, mut value) = view(rich, urls);
        value["kind"] = json!(if kind == "input" { "slider" } else { kind });
        out.insert(format!("application/vnd.monty.{kind}+json"), value);
    }
    Value::Object(out)
}

fn view(rich: &Rich, urls: Urls) -> (&'static str, Value) {
    match rich {
        Rich::Dist(d) => ("distribution", distribution(d)),
        Rich::Table(t) => ("table", table(t)),
        Rich::Chart(svg) => ("chart", json!({"svg": svg})),
        Rich::Image(i) => ("image", image(i, urls)),
        Rich::Gallery(images) => ("gallery", json!({"images": images.iter().map(|i| image(i, urls)).collect::<Vec<_>>()})),
        Rich::Colour(c) => ("colour", json!({"hex": colour(*c), "r": c[0], "g": c[1], "b": c[2], "a": c[3], "luma": luma(*c)})),
        Rich::Colours(cs) => ("colours", json!({"colours": cs.iter().map(|c| colour(*c)).collect::<Vec<_>>()})),
        Rich::Fields(fields) => {
            let one = |(name, s): &(String, Shown)| json!({"name": name, "data": data(s, urls)});
            ("fields", json!({"fields": fields.iter().map(one).collect::<Vec<_>>()}))
        }
        Rich::Items(items, total) => {
            ("items", json!({"items": items.iter().map(|s| json!({"data": data(s, urls)})).collect::<Vec<_>>(), "total": total}))
        }
        Rich::Slider(s) => ("input", slider(s)),
        Rich::Player(p) => player(p, urls),
    }
}

pub fn colour(c: [u8; 4]) -> String {
    let [r, g, b, a] = c;
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

/// Rec. 709, over the encoded channels, as a colour's own `luma` has it.
pub fn luma([r, g, b, _]: [u8; 4]) -> f64 {
    let luma = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
    (luma * 100.0).round() / 100.0
}

fn slider(s: &Slider) -> Value {
    json!({
        "binding": s.binding, "minimum": s.minimum, "maximum": s.maximum, "value": s.value,
        "default": s.default, "step": s.step, "label": s.label,
    })
}

fn table(t: &Table) -> Value {
    let cell = |c: &Cell| match c {
        Cell::Text(t) => json!(t),
        Cell::Missing => Value::Null,
    };
    json!({
        "columns": t.columns.iter().map(|(name, numeric)| json!({"name": name, "numeric": numeric})).collect::<Vec<_>>(),
        "rows": t.rows.iter().map(|r| r.iter().map(cell).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "total": t.total,
    })
}

fn distribution(d: &Dist) -> Value {
    let mut out = json!({
        "label": d.label, "via": d.via, "sample_count": d.samples, "effective_samples": d.effective,
        "preferred": d.preferred,
    });
    if let Some(s) = &d.summary {
        let [a, b, c, e, f] = s.quantiles;
        out["summary"] = json!({
            "mean": s.mean, "sd": s.sd, "min": s.min, "max": s.max,
            "quantiles": {"0.05": a, "0.25": b, "0.5": c, "0.75": e, "0.95": f},
        });
    }
    let value = |v: Value, p: f64| json!({"value": v, "probability": p});
    let (domain, key, parts): (&str, &str, Vec<Value>) = match &d.domain {
        Domain::Boolean(p) => ("boolean", "values", vec![value(json!(false), 1.0 - p), value(json!(true), *p)]),
        Domain::Categorical(parts) => ("categorical", "values", parts.iter().map(|(v, p)| value(json!(v), *p)).collect()),
        Domain::Discrete(parts) => ("discrete", "values", parts.iter().map(|(v, p)| value(json!(v), *p)).collect()),
        Domain::Continuous(bins) => {
            ("continuous", "bins", bins.iter().map(|(a, b, p)| json!({"start": a, "end": b, "probability": p})).collect())
        }
    };
    out["domain"] = json!(domain);
    out[key] = json!(parts);
    out
}

/// A probability and a score go under names of their own, so that a frontend
/// cannot show a ranking as a percentage by mistake.
fn claim(mut of: Value, evidence: &Option<Evidence>) -> Value {
    let (confidence, score, via) = match evidence {
        Some(Evidence::Probability { p, via }) => (Some(p), None, Some(via)),
        Some(Evidence::Score { score, via }) => (None, Some(score), Some(via)),
        None => (None, None, None),
    };
    (of["confidence"], of["score"], of["via"]) = (json!(confidence), json!(score), json!(via));
    of
}

/// How far to believe a claim, in a few characters.
pub fn sure(evidence: &Option<Evidence>) -> String {
    match evidence {
        Some(Evidence::Probability { p, .. }) => format!(" {:.0}%", p * 100.0),
        Some(Evidence::Score { score, .. }) => format!(" score {score:.2}"),
        None => String::new(),
    }
}

/// Where an answer came from.
pub fn operation(e: &Event) -> Value {
    let status = if e.status == Status::Cached { "cached" } else { "computed" };
    json!({"operation": e.operation, "status": status, "provider": e.model, "input": e.input})
}

fn image(i: &Image, urls: Urls) -> Value {
    let region = |r: &monty_vm::Region| claim(json!({"box": r.area, "label": r.label}), &r.evidence);
    json!({
        "kind": "image",
        "artifact": {"url": urls(&picture(i)), "mime": i.mime},
        "name": i.name, "width": i.width, "height": i.height,
        "regions": i.regions.iter().map(region).collect::<Vec<_>>(),
    })
}

fn player(p: &Player, urls: Urls) -> (&'static str, Value) {
    let artifact = recording(p);
    let span = |s: &Span| claim(json!({"start": s.start, "end": s.end, "label": s.label}), &s.evidence);
    let mut out = json!({
        "artifact": {"url": urls(&artifact), "mime": artifact.mime()},
        "start": p.start, "end": p.end, "via": p.via,
        "clips": p.clips.iter().map(span).collect::<Vec<_>>(),
    });
    if p.words.is_empty() {
        return (if p.medium == Medium::Audio { "audio" } else { "video" }, out);
    }
    out["text"] = json!(p.words.iter().map(|w| w.label.as_str()).collect::<Vec<_>>().join(" "));
    out["words"] = p.words.iter().map(|w| json!({"start": w.start, "end": w.end, "word": w.label})).collect();
    ("transcript", out)
}
