//! What the commands ask of the checker.

use crate::lint::{Finding, Severity};
use monty_check::algebra::Subst;
use monty_check::{Checked, Checker, HoleFact, Loader, Target, Ty, Type};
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

/// Finds modules on disk and in the binary.
pub fn loader() -> Rc<Loader> {
    Loader::new(monty_std::PACKAGES.iter().map(|p| (p.name, p.source)))
}

/// The same, for source nobody has vouched for.
pub fn loader_within(root: &Path) -> Rc<Loader> {
    Loader::within(root, monty_std::PACKAGES.iter().map(|p| (p.name, p.source)))
}

/// Everything wrong with a program, in the order it was found.
pub fn mistakes(checker: &Checker, checked: &Checked) -> Vec<Finding> {
    let diags = checked.diags.iter().map(|d| Finding {
        line: d.line,
        col: d.col,
        end: d.end,
        severity: Severity::Error,
        message: d.message.clone(),
        hint: d.hint.clone(),
    });
    let holes = checked.holes.iter().map(|h| Finding {
        line: h.pos.line,
        col: h.pos.col,
        end: h.pos.col + 1,
        severity: Severity::Hole,
        message: hole_message(checker, h),
        hint: fits(checker, h),
    });
    diags.chain(holes).collect()
}

pub fn hole_message(checker: &Checker, hole: &HoleFact) -> String {
    let unknown = matches!(*hole.required, Type::Var(_));
    let wants = if unknown { String::new() } else { format!(", where {} fits", checker.pretty(&hole.required)) };
    format!("typed hole remains in the program{wants}")
}

/// How many names a hint for a hole lists.
const OFFERED: usize = 5;

/// What is in scope at a hole and fits it, nearest first. A value goes ahead
/// of a call, since a call still has arguments to fill in.
pub fn fits(checker: &Checker, hole: &HoleFact) -> Option<String> {
    if matches!(*hole.required, Type::Var(_)) {
        return None;
    }
    // An optional takes anything its payload does, and a type nothing pinned
    // down would match everything.
    let fits = |t: &Ty| !matches!(**t, Type::Var(_)) && Subst::default().assignable(t, &hole.required);
    let nearest = || hole.scope.iter().rev();
    let values = nearest().filter(|(_, t)| fits(t)).map(|(name, _)| name.to_string());
    let calls = nearest().filter_map(|(name, t)| match &**t {
        Type::Fn(f) if f.tyvars.is_empty() && fits(&f.ret) => {
            Some(if f.params.is_empty() { format!("{name}()") } else { format!("{name}(...)") })
        }
        _ => None,
    });
    let mut names: Vec<String> = values.chain(calls).collect();
    let more = names.len() > OFFERED;
    names.truncate(OFFERED);
    match names.pop() {
        None => Some(format!("write a {}, since nothing in scope is one", checker.pretty(&hole.required))),
        Some(last) if names.is_empty() => Some(last),
        Some(last) if more => Some(format!("{}, {last} and others", names.join(", "))),
        Some(last) => Some(format!("{} or {last}", names.join(", "))),
    }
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
    check(&mut Checker::new(Some(path.to_path_buf()), loader()), tree).1
}

/// Checks a file, and the call of its `main` that running it would make.
pub fn check(checker: &mut Checker, tree: &[Stmt]) -> (Checked, Vec<Finding>) {
    let checked = checker.check(tree);
    let mut found = mistakes(checker, &checked);
    if let (true, Some(line)) = (found.is_empty(), main_line(tree)) {
        let call = monty_syntax::parse(MAIN).expect("a call with no arguments parses");
        let main = checker.check(&call);
        found.extend(mistakes(checker, &main).into_iter().map(|f| Finding { line, col: 0, ..f }));
    }
    found.extend(checked.disconnected.iter().map(|p| Finding {
        line: p.line,
        col: p.col,
        end: p.col + 1,
        severity: Severity::Warning,
        message: "the evidence shares no draws with the prior".into(),
        hint: Some("give the distribution a name and use it in both the prior and the evidence".into()),
    }));
    (checked, found)
}

/// How `monty run` starts a program that has a `main`.
pub const MAIN: &str = "main()";

/// The line of a file's own `main`. A test or an import leaves it alone, which
/// is what lets a program be tested without running.
pub fn main_line(tree: &[Stmt]) -> Option<u32> {
    tree.iter().find_map(|s| match &s.kind {
        StmtKind::Fn(f) if f.sig.name == "main" => Some(f.sig.pos.line),
        _ => None,
    })
}

/// The services each function reaches, a line for each.
pub fn needs(path: &Path, source: &str) -> Result<String, String> {
    let tree = monty_derive::parse(source).map_err(|e| e.to_string())?;
    let mut checker = Checker::new(Some(path.to_path_buf()), loader());
    let checked = checker.check(&tree);
    let mistakes = mistakes(&checker, &checked);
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
    described(spec, "")
}

/// A package in the binary, whatever a folder nearby is called.
pub fn shipped(name: &str) -> Result<Package, String> {
    described(name, "std:")
}

fn described(spec: &str, from: &str) -> Result<Package, String> {
    let loader = loader();
    let module = loader.load(spec, from, None).map_err(|e| e.error.to_string())?;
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
