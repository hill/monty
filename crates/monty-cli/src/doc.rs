//! `monty doc`, and the doc examples that `monty test` runs.

use crate::facts;
use crate::lsp::words::BUILTINS;
use monty_check::nearest::nearest;
use crate::out::{complain, say};
use crate::project;
use monty_check::services::PRELUDE_SOURCE;
use monty_syntax::ast::*;
use monty_syntax::format::{signature, type_source};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// One `#=>` example lifted out of a doc comment.
pub struct Doctest {
    pub expression: String,
    pub expected: String,
    pub line: u32,
}

struct Entry {
    name: String,
    kind: &'static str,
    signature: String,
    doc: Option<Doc>,
    file: String,
    line: u32,
}

pub fn run(target: &str, as_json: bool) -> i32 {
    let path = Path::new(target);
    let result = match target {
        _ if path.is_file() => file(path),
        "builtins" => builtins(),
        _ => facts::package(target).and_then(package),
    };
    match result {
        Err(message) => {
            complain!("{target}: {message}");
            1
        }
        Ok((page, _)) if as_json => {
            say!("{}", serde_json::to_string_pretty(&page).unwrap_or_default());
            0
        }
        Ok((_, entries)) => {
            crate::out::print(&entries.iter().map(Entry::text).collect::<Vec<_>>().join("\n"));
            0
        }
    }
}

/// A shipped package as an agent reads it, or one of its names. What it says
/// about itself comes first.
pub fn shipped(name: &str, only: Option<&str>) -> Result<String, String> {
    let (page, entries) = package(facts::shipped(name)?)?;
    if let Some(only) = only {
        let found = entries.iter().find(|e| e.name == only).map(Entry::text);
        return found.ok_or_else(|| {
            let close = nearest(only, entries.iter().map(|e| e.name.as_str()));
            let hint = close.map(|c| format!("\n  try: {name}.{c}")).unwrap_or_default();
            format!("{name} has no '{only}'{hint}")
        });
    }
    let about = ["summary", "description", "example"].iter().filter_map(|k| page[*k].as_str()).filter(|t| !t.is_empty());
    let entries = entries.iter().map(Entry::text);
    Ok(about.map(|t| format!("{t}\n")).chain(entries).collect::<Vec<_>>().join("\n"))
}

/// The first line of what a package says about itself.
pub fn summary(source: &str) -> String {
    banner(source).0
}

type Page = (Value, Vec<Entry>);

fn file(path: &Path) -> Result<Page, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let entries = entries(&project::read(path)?, &name, &HashMap::new())?;
    let page = json!({
        "name": path.file_stem().unwrap_or_default().to_string_lossy(),
        "path": path.to_string_lossy(),
        "files": [name],
        "entries": entries.iter().map(Entry::json).collect::<Vec<_>>(),
        "summary": "",
        "uses": [],
        "native": false,
    });
    Ok((page, entries))
}

/// The names a program has without a `use`. The source of the builtins puts
/// them under headings, and the services come after.
fn builtins() -> Result<Page, String> {
    let mut all = entries(BUILTINS, "builtins.mt", &HashMap::new())?;
    let heads = BUILTINS.lines().zip(1..).filter_map(|(l, at)| Some((l.strip_prefix("# ---- ")?.trim_end_matches(['-', ' ']), at)));
    let heads: Vec<(&str, u32)> = heads.collect();
    let mut groups = Vec::new();
    for (i, (title, from)) in heads.iter().enumerate() {
        let to = heads.get(i + 1).map_or(u32::MAX, |(_, at)| *at);
        let names: Vec<&str> = all.iter().filter(|e| (*from..to).contains(&e.line)).map(|e| e.name.as_str()).collect();
        groups.push(json!({"title": title, "names": names}));
    }
    let services = entries(PRELUDE_SOURCE, "prelude.mt", &HashMap::new())?;
    groups.push(json!({"title": "services", "names": services.iter().map(|e| &e.name).collect::<Vec<_>>()}));
    all.extend(services);
    let page = json!({"groups": groups, "entries": all.iter().map(Entry::json).collect::<Vec<_>>()});
    Ok((page, all))
}

fn package(found: facts::Package) -> Result<Page, String> {
    let (mut all, mut uses, mut native) = (Vec::new(), Vec::new(), false);
    for (file, source) in &found.files {
        all.extend(entries(source, file, &found.types)?);
        for s in monty_syntax::parse(source).map_err(|e| e.to_string())? {
            match s.kind {
                StmtKind::Use { path, .. } if !path.starts_with("./") && !path.starts_with("../") => {
                    if !uses.contains(&path) {
                        uses.push(path);
                    }
                }
                StmtKind::NativeFn(_) | StmtKind::NativeType { .. } => native = true,
                _ => {}
            }
        }
    }
    let (summary, description, example) = found.files.first().map(|(_, s)| banner(s)).unwrap_or_default();
    let page = json!({
        "name": monty_syntax::parser::default_alias(&found.name),
        "path": found.path,
        "summary": summary,
        "description": description,
        "example": example,
        "files": found.files.iter().map(|(f, _)| f).collect::<Vec<_>>(),
        "entries": all.iter().map(Entry::json).collect::<Vec<_>>(),
        "uses": uses,
        "native": native,
    });
    Ok((page, all))
}

impl Entry {
    fn text(&self) -> String {
        let mut out = format!("{}\n", self.signature);
        for line in self.doc.iter().flat_map(|d| d.text.split('\n')) {
            out += &if line.is_empty() { "\n".to_string() } else { format!("  {line}\n") };
        }
        out
    }

    fn json(&self) -> Value {
        let doctests: Vec<Value> = examples(self.doc.as_ref())
            .into_iter()
            .map(|d| json!({"expression": d.expression, "expected": d.expected, "line": d.line}))
            .collect();
        json!({
            "name": self.name,
            "kind": self.kind,
            "signature": self.signature,
            "doc": self.doc.as_ref().map(|d| &d.text),
            "doctests": doctests,
            "file": self.file,
            "line": self.line,
        })
    }
}

/// Every public declaration in one file. `types` holds the ones a `let` was
/// given by the checker rather than by its author.
fn entries(source: &str, file: &str, types: &HashMap<String, String>) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for s in monty_syntax::parse(source).map_err(|e| e.to_string())? {
        let Some((name, kind, signature)) = describe(&s.kind, types).map_err(|e| e.to_string())? else { continue };
        if !name.starts_with('_') {
            out.push(Entry { name, kind, signature, doc: s.doc, file: file.to_string(), line: s.pos.line });
        }
    }
    Ok(out)
}

pub fn describe(
    kind: &StmtKind,
    types: &HashMap<String, String>,
) -> monty_syntax::Result<Option<(String, &'static str, String)>> {
    Ok(Some(match kind {
        StmtKind::Fn(f) => (f.sig.name.clone(), "fn", format!("fn {}", signature(&f.sig)?)),
        StmtKind::NativeFn(sig) => (sig.name.clone(), "native fn", format!("fn {}", signature(sig)?)),
        StmtKind::NativeType { name } => (name.clone(), "native type", format!("native type {name}")),
        StmtKind::Type { name, tyvars, ty } => {
            let vars = if tyvars.is_empty() { String::new() } else { format!("[{}]", tyvars.join(", ")) };
            (name.clone(), "type", format!("type {name}{vars} = {}", type_source(ty)))
        }
        StmtKind::Let { name, .. } => {
            let ty = types.get(name).map(|t| format!(": {t}")).unwrap_or_default();
            (name.clone(), "let", format!("let {name}{ty}"))
        }
        StmtKind::Service(s) => {
            let mut text = format!("service {} {{\n", s.name);
            for op in &s.ops {
                text += &format!("  fn {}\n", signature(op)?);
            }
            (s.name.clone(), "service", text + "}")
        }
        StmtKind::Layer(l) => {
            let head = Signature {
                pos: Pos::default(),
                name: l.name.clone(),
                tyvars: TyVars::default(),
                params: l.params.clone(),
                ret: None,
                needs: None,
                doc: None,
                attrs: Vec::new(),
            };
            let params = if l.params.is_empty() { l.name.clone() } else { signature(&head)? };
            (l.name.clone(), "layer", format!("layer {params}: {}", l.service))
        }
        _ => return Ok(None),
    }))
}

/// Every `#=>` example in a doc comment, in source order.
pub fn examples(doc: Option<&Doc>) -> Vec<Doctest> {
    let Some(doc) = doc else { return Vec::new() };
    doc.text
        .split('\n')
        .zip(doc.line..)
        .filter_map(|(text, line)| {
            let (expression, expected) = text.split_once("#=>")?;
            let (expression, expected) = (expression.trim().to_string(), expected.trim().to_string());
            (!expression.is_empty()).then_some(Doctest { expression, expected, line })
        })
        .collect()
}

/// A module's own description, from the run of `#` comments it opens with: a
/// summary, then paragraphs split by a bare `#`, then an indented example.
fn banner(source: &str) -> (String, String, String) {
    let body = source
        .lines()
        .map(str::trim)
        .take_while(|l| l.starts_with('#') && !l.starts_with("##"))
        .map(|l| &l[1..]);
    let (mut paragraphs, mut example, mut open) = (Vec::<String>::new(), Vec::new(), false);
    for line in body {
        if line.starts_with("    ") && !line.trim().is_empty() {
            example.push(line);
        } else if line.trim().is_empty() {
            open = false;
        } else if let (true, Some(last)) = (open, paragraphs.last_mut()) {
            *last += &format!(" {}", line.trim());
        } else {
            paragraphs.push(line.trim().to_string());
            open = true;
        }
    }
    // The comment marker is already off the front, so the example loses
    // whatever indent its own lines share.
    let pad = example.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    let example: Vec<&str> = example.iter().map(|l| &l[pad..]).collect();
    let rest = paragraphs.get(1..).unwrap_or(&[]).join(" ");
    (paragraphs.first().cloned().unwrap_or_default(), rest, example.join("\n"))
}
