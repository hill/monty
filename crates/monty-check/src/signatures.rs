//! Every built-in method's type, written once in monty's own notation.
//!
//! A line of `signatures.txt` reads `receiver.name(params) -> return | doc`.
//! `?` after a parameter's name marks one that may be left out, and a bare `*`
//! starts the ones a caller must pass by name. A single capital is a type
//! variable, bound to the receiver's element type where the receiver has one.

use rustc_hash::FxHashMap;
use std::sync::OnceLock;

/// A type in the table. It describes `T[]` before any list exists, so it holds
/// a shape, and a call binds that to real types.
#[derive(Debug)]
pub enum Shape {
    Var(&'static str),
    Name(&'static str),
    List(Box<Shape>),
    Opt(Box<Shape>),
    App(&'static str, Vec<Shape>),
    Fn(Vec<Shape>, Box<Shape>),
    Tuple(Vec<Shape>),
    Record(Vec<(&'static str, Shape)>),
}

#[derive(Debug)]
pub struct SigParam {
    pub name: &'static str,
    pub ty: Shape,
    pub optional: bool,
    pub named_only: bool,
}

#[derive(Debug)]
pub struct Sig {
    /// The receiver as written. A method may want a narrower one than it
    /// dispatches on, so `sum` says `num[]` and still answers on any list,
    /// where it reports the mismatch itself.
    pub recv: &'static str,
    pub shape: Shape,
    /// The receiver it dispatches on.
    pub key: &'static str,
    pub name: &'static str,
    pub params: Vec<SigParam>,
    pub ret: Shape,
    pub doc: &'static str,
}

pub struct Table {
    sigs: Vec<Sig>,
    index: FxHashMap<(&'static str, &'static str), usize>,
}

impl Table {
    pub fn get(&'static self, key: &str, name: &str) -> Option<&'static Sig> {
        self.sigs.get(*self.index.get(&(key, name))?)
    }

    pub fn all(&'static self) -> &'static [Sig] {
        &self.sigs
    }
}

pub fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let sigs: Vec<Sig> = include_str!("signatures.txt").lines().filter(|l| !l.is_empty()).map(line).collect();
        let index = sigs.iter().enumerate().map(|(i, s)| ((s.key, s.name), i)).collect();
        Table { sigs, index }
    })
}

/// Every meaning of a bare method name.
pub fn by_name(name: &str) -> impl Iterator<Item = &'static Sig> + '_ {
    table().all().iter().filter(move |s| s.name == name)
}

/// The host services a method reaches, for one that leaves the program. A
/// video comes apart in a process of its own.
pub fn reaches(key: &str, name: &str) -> &'static [&'static str] {
    match (key, name) {
        ("Image", "save") => &["Fs"],
        ("Image", "pixels") | ("Transcript", _) => &[],
        ("Audio" | "Video", "duration") | ("Video", "frames") => &["Proc"],
        ("Image" | "Audio", _) | ("Video", "text") => &["Model"],
        ("Video", _) => &["Model", "Proc"],
        ("Socket", _) => &["Net"],
        ("T[]", "shuffle") => &["Random"],
        _ => &[],
    }
}

fn line(text: &'static str) -> Sig {
    let (head, doc) = text.split_once('|').expect("a line has a doc");
    let open = head.find('(').expect("a line has parameters");
    let close = closing(head, open);
    let (call, ret) = (&head[..close], after_arrow(&head[close + 1..]));
    let (recv, name) = call[..open].rsplit_once('.').expect("a line has a receiver");
    let mut params = Vec::new();
    let mut named_only = false;
    for piece in split_top(&call[open + 1..]) {
        if piece == "*" {
            named_only = true;
            continue;
        }
        let (name, ty) = piece.split_once(':').expect("a parameter has a type");
        params.push(SigParam {
            name: name.trim_end_matches('?'),
            ty: shape(ty),
            optional: name.ends_with('?'),
            named_only,
        });
    }
    let recv = recv.trim();
    let key = if recv.ends_with("[]") {
        "T[]"
    } else {
        ["Stream[T]", "Table[T]", "Column[T]", "Dist[T]"]
            .into_iter()
            .find(|k| recv.starts_with(&k[..k.len() - 2]))
            .unwrap_or(recv)
    };
    Sig { recv, shape: shape(recv), key, name, params, ret: shape(ret), doc: doc.trim() }
}

fn closing(text: &str, open: usize) -> usize {
    let mut depth = 0;
    for (i, c) in text.char_indices().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i;
        }
    }
    text.len()
}

fn after_arrow(text: &'static str) -> &'static str {
    text.trim().strip_prefix("->").expect("an arrow follows the parameters")
}

fn split_top(text: &'static str) -> Vec<&'static str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(text[start..].trim());
    out.retain(|p| !p.is_empty());
    out
}

fn shape(text: &'static str) -> Shape {
    let text = text.trim();
    if text.starts_with("fn(") {
        let close = closing(text, 2);
        let params = split_top(&text[3..close]).into_iter().map(shape).collect();
        return Shape::Fn(params, Box::new(shape(after_arrow(&text[close + 1..]))));
    }
    if let Some(inner) = text.strip_suffix('?') {
        return Shape::Opt(Box::new(shape(inner)));
    }
    if let Some(inner) = text.strip_suffix("[]") {
        return Shape::List(Box::new(shape(inner)));
    }
    if let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        return Shape::Tuple(split_top(inner).into_iter().map(shape).collect());
    }
    if let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        let field = |p: &'static str| {
            let (name, ty) = p.split_once(':').expect("a field has a type");
            (name.trim(), shape(ty))
        };
        return Shape::Record(split_top(inner).into_iter().map(field).collect());
    }
    if let Some((head, tail)) = text.split_once('[') {
        return Shape::App(head, split_top(&tail[..tail.len() - 1]).into_iter().map(shape).collect());
    }
    if text.len() == 1 { Shape::Var(text) } else { Shape::Name(text) }
}

impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let all = |ts: &[Shape]| ts.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", ");
        match self {
            Shape::Var(n) | Shape::Name(n) => write!(f, "{n}"),
            Shape::List(t) => write!(f, "{t}[]"),
            Shape::Opt(t) => write!(f, "{t}?"),
            Shape::App(n, ts) => write!(f, "{n}[{}]", all(ts)),
            Shape::Tuple(ts) => write!(f, "({})", all(ts)),
            Shape::Fn(ps, r) => write!(f, "fn({}) -> {r}", all(ps)),
            Shape::Record(fields) => {
                let shown: Vec<_> = fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                write!(f, "{{{}}}", shown.join(", "))
            }
        }
    }
}

impl Sig {
    /// What a call that did not fit should have looked like.
    pub fn wants(&self) -> String {
        let shown = |p: &SigParam| format!("{}{}: {}", p.name, if p.optional { "?" } else { "" }, p.ty);
        let positional: Vec<_> = self.params.iter().filter(|p| !p.named_only).map(shown).collect();
        let keyword: Vec<_> = self.params.iter().filter(|p| p.named_only).map(|p| format!("{}:", p.name)).collect();
        if positional.is_empty() && keyword.is_empty() {
            return format!("{} takes no arguments", self.name);
        }
        let mut text = if positional.is_empty() {
            format!("{} takes", self.name)
        } else {
            format!("{} wants ({})", self.name, positional.join(", "))
        };
        if !keyword.is_empty() {
            text += " ";
            text += &keyword.join(if keyword.len() < 3 { " and " } else { ", " });
        }
        text
    }
}
