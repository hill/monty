//! `monty lint`

use crate::facts;
use crate::notebook::analysis::analyse;
use crate::notebook::document::Document;
use crate::out::{complain, say};
use crate::project;
use monty_check::Loader;
use monty_syntax::cells::CellKind;
use serde_json::json;
use std::path::Path;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Severity {
    Error,
    Warning,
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
            .map(|(path, f)| {
                let mut row = json!({"path": path, "line": f.line, "col": f.col, "message": f.message, "hint": f.hint});
                if f.severity == Severity::Warning {
                    row["severity"] = json!("warning");
                }
                row
            })
            .collect();
        say!("{}", serde_json::Value::from(list));
    } else {
        for (path, f) in &findings {
            let line = if f.line > 0 { format!(":{}", f.line) } else { String::new() };
            let col = if f.line > 0 && f.col > 0 { format!(":{}", f.col) } else { String::new() };
            let level = if f.severity == Severity::Warning { "warning" } else { "error" };
            complain!("{path}{line}{col}: {level}: {}", f.message);
            if let Some(hint) = &f.hint {
                complain!("  try: {hint}");
            }
        }
    }
    i32::from(findings.iter().any(|(_, f)| f.severity != Severity::Warning))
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
    let mut found = of_cells(&source, Some(path), &facts::loader());
    found.extend(facts::findings(path, &tree));
    found
}

/// What a notebook cannot do that a program can. Its cells have no order of
/// their own, so a name belongs to one of them and only that one may change
/// it.
pub fn of_cells(source: &str, path: Option<&Path>, loader: &Rc<Loader>) -> Vec<Finding> {
    let document = Document::new(source.to_string());
    if !document.cells.iter().any(|c| c.marked) {
        return Vec::new();
    }
    let found = analyse(&document, path, loader.clone());
    let mut out: Vec<Finding> =
        found.problems.into_iter().map(|p| Finding { line: p.line, ..Finding::of_file(p.message) }).collect();
    // The file as a whole has parsed, but a marker can still split a
    // statement in two.
    for (index, cell) in document.cells.iter().enumerate().filter(|(_, c)| c.kind == CellKind::Code) {
        if let Err(e) = monty_syntax::parse(&cell.source) {
            let line = cell.start_line + e.line.max(1) - 1;
            out.push(Finding { line, ..Finding::of_file(format!("cell {index} does not stand alone: {}", e.message)) });
        }
    }
    out.sort_by_key(|f| f.line);
    out
}
