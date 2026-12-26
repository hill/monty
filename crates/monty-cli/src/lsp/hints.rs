//! `monty hints`, what every name in a program is, for a page that shows code.

use super::analysis::{Analysis, World};
use super::features::View;
use super::members::Kind;
use super::text::{read, Program};
use super::words::{builtins, host, ATTRIBUTES, WORDS};
use crate::facts::loader;
use crate::out::{complain, say};
use monty_check::Checker;
use monty_syntax::parser::BUILTIN_TYPES;
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

pub fn run(path: Option<&String>) -> i32 {
    let source = match path {
        Some(path) => crate::project::read(Path::new(path)),
        None => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).map(|_| text).map_err(|e| crate::out::reason(&e))
        }
    };
    match source.and_then(|s| hints(&s, path.map(Path::new))) {
        Ok(found) => {
            say!("{}", Value::from(found));
            0
        }
        Err(why) => {
            complain!("error: {why}");
            1
        }
    }
}

/// Lines and columns count from 0, in UTF-16 units, as an editor's do.
fn hints(source: &str, path: Option<&Path>) -> Result<Vec<Value>, String> {
    let tree = monty_derive::parse(source).map_err(|e| e.to_string())?;
    let mut uses = String::new();
    if path.is_none() {
        // An example on a page reaches a package by naming it.
        for name in Checker::new(None, loader()).autouse(&tree) {
            uses += &format!("use \"{name}\"\n");
        }
    }
    let above = uses.lines().count() as u64;
    let world = World::default();
    let program = Program::document("page", path.map(Path::to_path_buf), uses + source);
    let good = Analysis::of(&world, program.with(program.source.clone())).map_err(|(_, f)| f.message)?;
    let packages: Vec<(String, String)> = good
        .modules()
        .into_iter()
        .filter_map(|(alias, module)| match &module.target {
            monty_check::Target::Shipped(name) => Some((alias, name.to_string())),
            monty_check::Target::Path(_) => None,
        })
        .collect();
    let package = |alias: &str| packages.iter().find(|(a, _)| a == alias).map(|(_, name)| name.clone());
    let view = View { world: &world, program: &program, good: Some(&good) };
    let (builtins, host) = (builtins(), host());

    let mut out = Vec::new();
    let mut at = 0;
    while at < program.chars.len() {
        let Some((start, end, word)) = program.word(at).filter(|(s, ..)| *s == at) else {
            at += 1;
            continue;
        };
        at = end;
        let reading = read(&program.chars[..start]);
        if reading.in_string() || reading.in_comment || word.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let owner = program.dot_before(start).map(|dot| {
            let from = super::text::word_start(&program.chars, dot);
            program.text(from, dot)
        });
        let (mut text, mut doc, mut kind, mut from) = (word.clone(), String::new(), "word", None);
        if program.chars[..start].ends_with(&['@']) {
            let Some((_, t, d)) = ATTRIBUTES.iter().find(|(n, ..)| *n == word) else { continue };
            (text, doc) = (t.to_string(), d.to_string());
        } else if let Some(m) = view.resolve(start) {
            kind = match m.kind {
                Kind::Function => "function",
                Kind::Method => "method",
                Kind::Field => "field",
                Kind::Type => "type",
                Kind::Value => "value",
                Kind::Service => "service",
            };
            from = owner.as_deref().and_then(package);
            if owner.is_none() && m.home.is_none() {
                let known = |all: &[super::members::Member]| all.iter().any(|b| b.name == word && b.text == m.text);
                from = (known(&builtins) || known(&host)).then(|| "builtins".to_string());
            }
            if let Some(name) = package(&word).filter(|_| owner.is_none() && m.text.starts_with("use ")) {
                (kind, from) = ("package", Some(name));
            }
            (text, doc) = (m.text, m.doc);
        } else if BUILTIN_TYPES.contains(&word.as_str()) || super::features::GENERIC.contains(&word.as_str()) {
            kind = "type";
        } else if let Some((_, t, d)) = WORDS.iter().find(|(n, ..)| *n == word).filter(|_| owner.is_none()) {
            (text, doc) = (t.to_string(), d.to_string());
        } else {
            continue;
        }
        let (_, range) = program.range(start, end);
        let Some(line) = range["start"]["line"].as_u64().and_then(|l| l.checked_sub(above)) else { continue };
        out.push(json!({
            "line": line,
            "col": range["start"]["character"],
            "end": range["end"]["character"],
            "text": text,
            "doc": doc,
            "kind": kind,
            "from": from,
        }));
    }
    Ok(out)
}
