//! Renaming. The edits are worked out first and then tried, and a rename that
//! would change what any name means is refused.

use super::analysis::{Analysis, Open, World};
use super::text::{is_word, read, Program};
use super::words::builtins;
use crate::project;
use monty_check::Target;
use monty_syntax::ast::*;
use monty_syntax::lexer::KEYWORDS;
use monty_syntax::parser::BUILTIN_TYPES;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

struct Edit {
    start: usize,
    end: usize,
    text: String,
}

/// The name a rename is about, by the place that declares it.
struct Subject {
    name: String,
    line: u32,
    col: u32,
    /// The statement at the top of the file, when that is what declares it.
    top: Option<usize>,
}

/// Where the name at an offset is, if it can be renamed.
pub fn prepare(good: &Analysis, offset: usize) -> Result<Value, String> {
    subject(good, offset)?;
    let (start, end, word) = good.program.word(offset).ok_or("there is no name here")?;
    Ok(json!({"range": good.program.range(start, end).1, "placeholder": word}))
}

fn subject(good: &Analysis, offset: usize) -> Result<Subject, String> {
    let program = &good.program;
    let (start, _, name) = program.word(offset).ok_or("there is no name here")?;
    let reading = read(&program.chars[..start]);
    if reading.in_string() || reading.in_comment {
        return Err("there is no name here".to_string());
    }
    if program.dot_before(start).is_some() {
        return Err(format!("'{name}' follows a dot, and a rename starts from a name that stands alone"));
    }
    let (line, col) = program.place(start);
    let top = |line: u32, col: u32| {
        good.tree.iter().position(|s| (s.pos.line, s.pos.col) == (line, col) && !matches!(s.kind, StmtKind::Module { .. }))
    };
    let mention = good.checked.occs.iter().find(|o| (o.line, o.col) == (line, col) && o.name.split('.').next() == Some(&name));
    if let Some(o) = mention.filter(|o| o.def_line > 0) {
        return Ok(Subject { name, line: o.def_line, col: o.def_col, top: top(o.def_line, o.def_col) });
    }
    let declares = |s: &Stmt| match &s.kind {
        StmtKind::Service(d) => d.name == name,
        StmtKind::Layer(d) => d.name == name,
        _ => false,
    };
    match good.tree.iter().find(|s| declares(s)) {
        Some(s) => Ok(Subject { name, line: s.pos.line, col: s.pos.col, top: top(s.pos.line, s.pos.col) }),
        None => Err(format!("'{name}' is not a name that a rename can follow")),
    }
}

pub fn rename(world: &World, good: &Analysis, offset: usize, new: &str) -> Result<Value, String> {
    let subject = subject(good, offset)?;
    let starts = new.starts_with(|c: char| c.is_alphabetic() || c == '_');
    if !starts || !new.chars().all(is_word) || KEYWORDS.contains(&new) {
        return Err(format!("'{new}' cannot be a name"));
    }
    if BUILTIN_TYPES.contains(&new) || builtins().iter().any(|m| m.name == new) {
        return Err(format!("'{new}' is built in"));
    }
    if new == subject.name {
        return Ok(json!({"changes": {}}));
    }
    let own = edits(good, &subject, new);
    let renamed = apply(&good.program, &own);
    let mut after = world.clone();
    if let Some(path) = &good.program.path {
        after.open.retain(|f| f.path != *path);
        after.open.push(Open { uri: good.program.uri.clone(), path: path.clone(), source: renamed.clone() });
    }

    let mut changes: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut others = Vec::new();
    for (path, alias) in importers(world, good, &subject) {
        let Some(source) = world.read(&path) else { continue };
        let program = Program::document(&world.uri(&path), Some(path.clone()), source);
        let found = mentions(&program, &subject.name).into_iter().filter(|(start, _)| {
            let dot = program.dot_before(*start);
            dot.is_some_and(|dot| program.word(dot).is_some_and(|(at, _, w)| w == alias && program.dot_before(at).is_none()))
        });
        let list: Vec<Edit> = found.map(|(start, end)| Edit { start, end, text: new.to_string() }).collect();
        if !list.is_empty() {
            after.open.retain(|f| f.path != path);
            after.open.push(Open { uri: world.uri(&path), path: path.clone(), source: apply(&program, &list) });
            record(&mut changes, &program, &list);
        }
        others.push(path);
    }

    let whole = Program::document(&good.program.uri, good.program.path.clone(), renamed);
    let trial = Analysis::of(&after, whole).map_err(|(_, e)| broken(&subject, new, &e.message))?;
    if trial.findings.len() > good.findings.len() {
        let known = |m: &str| good.findings.iter().any(|f| f.message == m);
        let fresh = trial.findings.iter().find(|f| !known(&f.message)).map_or("", |f| &f.message);
        return Err(broken(&subject, new, fresh));
    }
    if links(good) != links(&trial) {
        return Err(format!("'{new}' already means something else where '{}' is used", subject.name));
    }
    for path in others {
        let problems = |w: &World| {
            let program = Program::document("", Some(path.clone()), w.read(&path)?);
            Analysis::of(w, program).ok().map(|a| a.findings.into_iter().map(|f| f.message).collect::<Vec<_>>())
        };
        let (Some(before), Some(now)) = (problems(world), problems(&after)) else { continue };
        if now.len() > before.len() {
            let fresh = now.into_iter().find(|m| !before.contains(m)).unwrap_or_default();
            return Err(broken(&subject, new, &format!("{}: {fresh}", path.display())));
        }
    }
    record(&mut changes, &good.program, &own);
    let changes: Map<String, Value> = changes.into_iter().map(|(uri, list)| (uri, json!(list))).collect();
    Ok(json!({"changes": changes}))
}

fn broken(subject: &Subject, new: &str, message: &str) -> String {
    format!("renaming '{}' to '{new}' would break the program. {message}", subject.name)
}

fn record(changes: &mut BTreeMap<String, Vec<Value>>, program: &Program, edits: &[Edit]) {
    for e in edits {
        let (uri, range) = program.range(e.start, e.end);
        changes.entry(uri.to_string()).or_default().push(json!({"range": range, "newText": e.text}));
    }
}

fn apply(program: &Program, edits: &[Edit]) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for e in edits {
        out += &program.text(at, e.start);
        out += &e.text;
        at = e.end;
    }
    out + &program.text(at, program.chars.len())
}

/// Which mentions share a declaration, said without positions, so that two
/// versions of a program can be compared.
fn links(a: &Analysis) -> Vec<usize> {
    let mut seen: HashMap<(u32, u32), usize> = HashMap::new();
    let mut link = |o: &monty_check::Occ| {
        let next = seen.len();
        *seen.entry((o.def_line, o.def_col)).or_insert(next)
    };
    a.checked.occs.iter().map(&mut link).collect()
}

fn edits(good: &Analysis, subject: &Subject, new: &str) -> Vec<Edit> {
    let program = &good.program;
    let len = subject.name.chars().count();
    let mut at: BTreeMap<usize, Edit> = BTreeMap::new();
    let mut put = |start: usize, end: usize, text: String| {
        at.entry(start).or_insert(Edit { start, end, text });
    };
    let mut covered = Vec::new();
    for o in &good.checked.occs {
        let start = program.at(o.line, o.col);
        covered.push(start);
        if (o.def_line, o.def_col) != (subject.line, subject.col) || program.text(start, start + len) != subject.name {
            continue;
        }
        let declares = (o.line, o.col) == (o.def_line, o.def_col);
        let text = if declares && shorthand(program, start, start + len) {
            format!("{}: {new}", subject.name)
        } else {
            new.to_string()
        };
        put(start, start + len, text);
    }
    let Some(top) = subject.top.map(|i| &good.tree[i]) else {
        for (start, end) in named_arguments(good, subject) {
            put(start, end, new.to_string());
        }
        return at.into_values().collect();
    };
    if let StmtKind::Use { .. } = &top.kind {
        let (start, end) = program.whole_line(top.pos.line);
        let line = program.text(start, end);
        // The path is quoted, so what is after the last quote is the alias.
        let quote = start + line.chars().count() - line.chars().rev().position(|c| c == '"').unwrap_or(0);
        let written = mentions(program, &subject.name).into_iter().find(|(s, _)| *s >= quote && *s < end);
        match written {
            Some((start, end)) => put(start, end, new.to_string()),
            None => put(quote, quote, format!(" as {new}")),
        }
        return at.into_values().collect();
    }
    // The checker marks no mention where a layer names its service, after
    // `default` or in a `needs` list.
    for (start, end) in mentions(program, &subject.name) {
        let label = program.next(end) == Some(':');
        if !covered.contains(&start) && program.dot_before(start).is_none() && !label {
            put(start, end, new.to_string());
        }
    }
    for (start, end) in doc_references(program, &subject.name) {
        put(start, end, new.to_string());
    }
    at.into_values().collect()
}

/// Whether a name declared here is also the field it reads, as in
/// `let {name} = user`.
fn shorthand(program: &Program, start: usize, end: usize) -> bool {
    let reading = read(&program.chars[..start]);
    let before = program.chars[..start].iter().rev().find(|c| !c.is_whitespace());
    let after = program.chars[end..].iter().find(|c| !c.is_whitespace());
    reading.open.last().is_some_and(|(c, _)| *c == '{')
        && matches!(before, Some('{' | ','))
        && matches!(after, Some('}' | ','))
}

/// Every place a word stands in the code.
fn mentions(program: &Program, word: &str) -> Vec<(usize, usize)> {
    let hits = words(program, word).into_iter();
    hits.filter(|(start, _)| {
        let reading = read(&program.chars[..*start]);
        !reading.in_string() && !reading.in_comment
    })
    .collect()
}

fn words(program: &Program, word: &str) -> Vec<(usize, usize)> {
    let wanted: Vec<char> = word.chars().collect();
    let chars = &program.chars;
    let alone = |i: usize| (i == 0 || !is_word(chars[i - 1])) && chars.get(i + wanted.len()).is_none_or(|c| !is_word(*c));
    let hits = chars.windows(wanted.len()).enumerate().filter(|(i, w)| *w == wanted && alone(*i));
    hits.map(|(i, _)| (i, i + wanted.len())).collect()
}

/// `[name]` and `[name.part]` in doc comments, which the checker reads.
fn doc_references(program: &Program, word: &str) -> Vec<(usize, usize)> {
    let in_doc = |start: usize| {
        let line: String = program.chars[..start].iter().rev().take_while(|c| **c != '\n').collect();
        line.trim_end().ends_with("##")
    };
    let hits = words(program, word).into_iter();
    hits.filter(|(start, end)| {
        program.chars[..*start].ends_with(&['[']) && matches!(program.chars.get(*end), Some(']' | '.')) && in_doc(*start)
    })
    .collect()
}

/// Where callers give this parameter by name.
fn named_arguments(good: &Analysis, subject: &Subject) -> Vec<(usize, usize)> {
    let program = &good.program;
    let has = |params: &[Param]| params.iter().any(|p| (p.pos.line, p.pos.col) == (subject.line, subject.col));
    let owner = good.tree.iter().find(|s| match &s.kind {
        StmtKind::Fn(f) => has(&f.sig.params),
        StmtKind::Layer(l) => has(&l.params),
        _ => false,
    });
    let Some(owner) = owner else { return Vec::new() };
    let closed: HashMap<usize, usize> = read(&program.chars).pairs.iter().map(|(close, open)| (*open, *close)).collect();
    let mut out = Vec::new();
    for o in good.checked.occs.iter().filter(|o| (o.def_line, o.def_col) == (owner.pos.line, owner.pos.col)) {
        let open = program.at(o.line, o.end);
        let Some(close) = closed.get(&open).filter(|_| (o.line, o.col) != (o.def_line, o.def_col)) else { continue };
        out.extend(mentions(program, &subject.name).into_iter().filter(|(start, end)| {
            let inner = open < *start && start < close && program.next(*end) == Some(':');
            inner && read(&program.chars[..*start]).open.last().is_some_and(|(_, at)| *at == open)
        }));
    }
    out
}

/// Every file that can see the name, and what it calls this one.
fn importers(world: &World, good: &Analysis, subject: &Subject) -> Vec<(PathBuf, String)> {
    let Some(own) = good.program.path.as_deref() else { return Vec::new() };
    let is_use = subject.top.is_some_and(|i| matches!(good.tree[i].kind, StmtKind::Use { .. }));
    if subject.top.is_none() || is_use || subject.name.starts_with('_') {
        return Vec::new();
    }
    let mut files: Vec<PathBuf> = world.open.iter().map(|f| f.path.clone()).collect();
    let beside = own.parent().map(Path::to_path_buf);
    let roots = if world.roots.is_empty() { beside.into_iter().collect() } else { world.roots.clone() };
    roots.iter().for_each(|root| project::walk(root, &mut files));
    files.sort();
    files.dedup();
    let mut out = Vec::new();
    for path in files.into_iter().filter(|p| p != own) {
        let Some(source) = world.read(&path).filter(|s| s.contains(&subject.name)) else { continue };
        let Ok(tree) = monty_syntax::parse(&source) else { continue };
        for s in &tree {
            let StmtKind::Use { path: spec, alias } = &s.kind else { continue };
            let leads = match good.loader().resolve(spec, "", Some(&path)) {
                Ok(Target::Path(p)) => p == own || Some(p.as_path()) == own.parent(),
                _ => false,
            };
            if leads {
                out.push((path.clone(), alias.clone()));
            }
        }
    }
    out
}
