//! What the commands ask of the checker.

use crate::lint::Finding;
use monty_check::{Checked, Checker, Loader, Target};
use monty_syntax::ast::{Stmt, StmtKind};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

pub struct Package {
    pub name: String,
    pub path: String,
    /// Each file's name and text.
    pub files: Vec<(String, String)>,
    /// The type of every exported value.
    pub types: HashMap<String, String>,
}

/// The packages in the binary. Checking a program needs their source alone.
const PACKAGES: &[(&str, &str)] = &[
    ("csv", include_str!("../../monty-std/packages/csv.mt")),
    ("http", include_str!("../../monty-std/packages/http.mt")),
    ("sqlite", include_str!("../../monty-std/packages/sqlite.mt")),
    ("sys", include_str!("../../monty-std/packages/sys.mt")),
    ("web", include_str!("../../monty-std/packages/web.mt")),
];

/// Finds modules on disk and in the binary.
pub fn loader() -> Rc<Loader> {
    Loader::new(PACKAGES.iter().copied())
}

/// Everything wrong with a program, in the order it was found.
pub fn mistakes(checked: &Checked) -> Vec<Finding> {
    let diags = checked.diags.iter().map(|d| Finding {
        line: d.line,
        col: d.col,
        message: d.message.clone(),
        hint: d.hint.clone(),
    });
    let holes = checked.holes.iter().map(|h| Finding {
        line: h.pos.line,
        col: h.pos.col,
        message: "typed hole remains in the program".to_string(),
        hint: Some("ask `monty mentat` what fits here".to_string()),
    });
    diags.chain(holes).collect()
}

pub fn render(mistakes: &[Finding]) -> String {
    let lines: Vec<String> = mistakes
        .iter()
        .map(|f| {
            let at = match (f.line, f.col) {
                (0, _) => String::new(),
                (line, 0) => format!(" (line {line})"),
                (line, col) => format!(" (line {line}, col {col})"),
            };
            let hint = f.hint.as_ref().map(|h| format!("\n  try: {h}")).unwrap_or_default();
            format!("error{at}: {}{hint}", f.message)
        })
        .collect();
    lines.join("\n")
}

pub fn findings(path: &Path, tree: &[Stmt]) -> Vec<Finding> {
    mistakes(&Checker::new(Some(path.to_path_buf()), loader()).check(tree))
}

/// The services each function reaches, a line for each.
pub fn needs(path: &Path, source: &str) -> Result<String, String> {
    let tree = monty_derive::parse(source).map_err(|e| e.to_string())?;
    let mut checker = Checker::new(Some(path.to_path_buf()), loader());
    let mistakes = mistakes(&checker.check(&tree));
    if !mistakes.is_empty() {
        return Err(render(&mistakes));
    }
    let reached: HashMap<&str, Vec<&str>> =
        checker.names().map(|(name, b)| (&**name, b.needs.iter().map(|n| &**n).collect())).collect();
    let functions: Vec<&str> = tree
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Fn(f) => Some(f.sig.name.as_str()),
            _ => None,
        })
        .collect();
    let width = functions.iter().map(|n| n.chars().count()).max().unwrap_or(0);
    let line = |name: &str| {
        let list = reached.get(name).map(|n| n.join(", ")).unwrap_or_default();
        let list = if list.is_empty() { "{}".to_string() } else { format!("{{ {list} }}") };
        format!("{name:<width$}  needs {list}\n")
    };
    Ok(functions.into_iter().map(line).collect())
}

/// A package by the name a `use` would give it.
pub fn package(spec: &str) -> Result<Package, String> {
    let loader = loader();
    let module = loader.load(spec, None).map_err(|e| e.error.to_string())?;
    let (path, files) = match &module.target {
        Target::Path(p) if p.is_dir() => (p.display().to_string(), package_files(p)?),
        Target::Path(p) => {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (p.display().to_string(), vec![(name, module.source.to_string())])
        }
        Target::Shipped(name) => (name.to_string(), vec![(format!("{name}.mt"), module.source.to_string())]),
    };
    let printer = Checker::new(None, loader.clone());
    let types = module.values.iter().map(|(name, b)| (name.to_string(), printer.pretty(&b.ty))).collect();
    Ok(Package { name: spec.to_string(), path, files, types })
}

/// The files a package directory is made of, as the loader joins them.
fn package_files(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| crate::out::reason(&e))?;
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".mt") && !n.starts_with(['_', '.']))
        .collect();
    names.sort();
    names.into_iter().map(|n| Ok((n.clone(), crate::project::read(&dir.join(&n))?))).collect()
}

/// The monty source that each `@derive` writes, under the name it is on.
pub fn expand(_: &Path, source: &str) -> Result<String, String> {
    let written = monty_syntax::parse(source).and_then(|tree| monty_derive::expand(&tree)).map_err(|e| e.to_string())?;
    let modules: Vec<String> = written.iter().map(|(name, source)| format!("# {name}\n\n{source}")).collect();
    Ok(modules.join("\n"))
}
