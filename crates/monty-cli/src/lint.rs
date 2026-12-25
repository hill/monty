//! `monty lint`

use crate::facts;
use crate::out::{complain, say};
use crate::project;
use monty_syntax::ast::*;
use monty_syntax::cells::{cells, CellKind};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Severity {
    Error,
    /// A gap left on purpose while the code is being written.
    Hole,
}

pub struct Finding {
    /// 0 when it is about the whole file.
    pub line: u32,
    /// 0 when it is about the whole line.
    pub col: u32,
    pub end: u32,
    pub severity: Severity,
    pub message: String,
    pub hint: Option<String>,
}

impl Finding {
    fn of_file(message: String) -> Self {
        Finding { line: 0, col: 0, end: 0, severity: Severity::Error, message, hint: None }
    }

    pub fn of_line(e: monty_syntax::Error) -> Self {
        Finding { line: e.line, hint: e.hint, ..Finding::of_file(e.message) }
    }
}

pub fn run(paths: &[String], as_json: bool) -> i32 {
    let files = match project::files(paths) {
        Ok(files) => files,
        Err(status) => return status,
    };
    let mut findings = Vec::new();
    for path in files {
        let found = lint(&path);
        findings.extend(found.into_iter().map(|f| (path.display().to_string(), f)));
    }
    if as_json {
        let list: Vec<_> = findings
            .iter()
            .map(|(path, f)| json!({"path": path, "line": f.line, "col": f.col, "message": f.message, "hint": f.hint}))
            .collect();
        say!("{}", serde_json::Value::from(list));
    } else {
        for (path, f) in &findings {
            let line = if f.line > 0 { format!(":{}", f.line) } else { String::new() };
            let col = if f.line > 0 && f.col > 0 { format!(":{}", f.col) } else { String::new() };
            complain!("{path}{line}{col}: error: {}", f.message);
            if let Some(hint) = &f.hint {
                complain!("  try: {hint}");
            }
        }
    }
    i32::from(!findings.is_empty())
}

fn lint(path: &Path) -> Vec<Finding> {
    let source = match project::read(path) {
        Ok(source) => source,
        Err(message) => return vec![Finding::of_file(message)],
    };
    let tree = match monty_derive::parse(&source) {
        Ok(tree) => tree,
        Err(e) => return vec![Finding::of_line(e)],
    };
    let mut found = of_cells(&source);
    found.extend(facts::findings(path, &tree));
    found
}

pub fn of_cells(source: &str) -> Vec<Finding> {
    notebook_errors(source).into_iter().map(Finding::of_file).collect()
}

/// What a notebook cannot do that a program can. Its cells have no order, so
/// a name belongs to one of them and only that one may change it.
fn notebook_errors(source: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let mut names = BTreeSet::new();
    let mut owners: HashMap<String, usize> = HashMap::new();
    for (index, cell) in cells(source).into_iter().enumerate() {
        if let Some(name) = cell.name {
            if names.contains(&name) {
                errors.push(format!("duplicate cell name '{name}'"));
            }
            names.insert(name);
        }
        if cell.kind == CellKind::Markdown {
            continue;
        }
        // The file as a whole has parsed, but a marker can still split a
        // statement in two.
        let tree = match monty_syntax::parse(&source[cell.start..cell.end]) {
            Ok(tree) => tree,
            Err(e) => {
                errors.push(format!("cell {index} does not stand alone: {}", e.message));
                continue;
            }
        };
        let mut changed = BTreeSet::new();
        mutations(&tree, &BTreeSet::new(), &mut changed);
        for name in changed {
            if let Some(owner) = owners.get(&name) {
                errors.push(format!(
                    "cell {index} mutates '{name}' from cell {owner}; define a new value with let instead"
                ));
            }
        }
        let defined: BTreeSet<String> = tree.iter().flat_map(definitions).collect();
        for name in defined {
            if let Some(owner) = owners.get(&name) {
                errors.push(format!("name '{name}' is defined by both cell {owner} and cell {index}"));
            }
            owners.insert(name, index);
        }
    }
    errors
}

fn definitions(s: &Stmt) -> Vec<String> {
    match &s.kind {
        StmtKind::Let { name, .. } | StmtKind::Type { name, .. } | StmtKind::NativeType { name } => vec![name.clone()],
        StmtKind::Use { alias, .. } => vec![alias.clone()],
        StmtKind::Fn(f) => vec![f.sig.name.clone()],
        StmtKind::NativeFn(sig) => vec![sig.name.clone()],
        StmtKind::Service(s) => vec![s.name.clone()],
        StmtKind::Layer(l) => vec![l.name.clone()],
        StmtKind::LetPair { first, second, .. } => vec![first.clone(), second.clone()],
        StmtKind::LetPattern { pattern, .. } => pattern.names().into_iter().map(str::to_string).collect(),
        StmtKind::Foreign { decls, .. } => decls
            .iter()
            .map(|d| match d {
                ForeignDecl::Struct { name, .. } | ForeignDecl::Fn { name, .. } => name.clone(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Names assigned without being declared in the same cell.
fn mutations(body: &[Stmt], outer: &BTreeSet<String>, found: &mut BTreeSet<String>) {
    let mut bound = outer.clone();
    for s in body {
        match &s.kind {
            StmtKind::Assign { target, .. } => {
                if let ExprKind::Name(name) = &target.kind {
                    if !bound.contains(name) {
                        found.insert(name.clone());
                    }
                }
            }
            StmtKind::Fn(f) => {
                bound.insert(f.sig.name.clone());
                let mut inner = bound.clone();
                for p in &f.sig.params {
                    inner.insert(p.name.clone());
                    inner.extend(p.pattern.iter().flat_map(|p| p.names()).map(str::to_string));
                }
                mutations(&f.body, &inner, found);
            }
            StmtKind::If { then, other, .. } => {
                mutations(then, &bound, found);
                mutations(other.as_deref().unwrap_or(&[]), &bound, found);
            }
            StmtKind::For { target, body, .. } => {
                let mut inner = bound.clone();
                inner.extend(target.names().into_iter().map(str::to_string));
                mutations(body, &inner, found);
            }
            StmtKind::While { body, .. } | StmtKind::AssertFails(body) => mutations(body, &bound, found),
            _ => bound.extend(definitions(s)),
        }
    }
}
