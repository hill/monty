//! What the checker knows about a program, and how to ask about one that is
//! only half written.

use super::text::{read, Program, Reading};
use super::uri::uri_of;
use crate::facts;
use crate::lint::{self, Finding};
use monty_check::algebra;
use monty_check::{Checked, Checker, HoleFact, Loader, Name, OccKind, Ty, Type};
use monty_syntax::ast::*;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A file an editor holds, whose text on disk may be older.
#[derive(Clone)]
pub struct Open {
    pub uri: String,
    pub path: PathBuf,
    pub source: String,
}

#[derive(Default, Clone)]
pub struct World {
    pub open: Vec<Open>,
    pub roots: Vec<PathBuf>,
}

impl World {
    fn loader(&self) -> Rc<Loader> {
        let loader = facts::loader();
        self.open.iter().for_each(|f| loader.override_source(&f.path, &f.source));
        loader
    }

    /// A file as the editor has it, or as the disk does.
    pub fn read(&self, path: &Path) -> Option<String> {
        let open = self.open.iter().find(|f| f.path == path).map(|f| f.source.clone());
        open.or_else(|| crate::project::read(path).ok())
    }

    /// The same spelling the editor used, since it compares them as text.
    pub fn uri(&self, path: &Path) -> String {
        let open = self.open.iter().find(|f| f.path == path).map(|f| f.uri.clone());
        open.unwrap_or_else(|| uri_of(path))
    }
}

pub struct Analysis {
    pub program: Program,
    pub tree: Block,
    pub checker: Checker,
    pub checked: Checked,
    pub findings: Vec<Finding>,
    /// What each top-level name reaches. The checker forgets its names when a
    /// program has mistakes, so these can come from the last one that had none.
    pub needs: HashMap<String, Vec<String>>,
    names: Vec<(Ty, String)>,
}

impl Analysis {
    // A program that does not parse goes back to the caller, who still needs it.
    #[allow(clippy::result_large_err)]
    pub fn of(world: &World, program: Program) -> Result<Analysis, (Program, Finding)> {
        Analysis::with(world.loader(), program)
    }

    /// The same, where the caller keeps the modules it has read.
    #[allow(clippy::result_large_err)]
    pub fn with(loader: Rc<Loader>, program: Program) -> Result<Analysis, (Program, Finding)> {
        let tree = match monty_derive::parse(&program.source) {
            Ok(tree) => tree,
            Err(e) => return Err((program, Finding::of_line(e))),
        };
        let mut checker = Checker::new(program.path.clone(), loader);
        let (checked, mut findings) = facts::check(&mut checker, &tree);
        findings.extend(lint::of_cells(&program.source, program.path.as_deref(), checker.loader()));
        let needs = checker
            .names()
            .map(|(name, b)| (name.to_string(), b.needs.iter().map(|n| algebra::short(n).to_string()).collect()))
            .collect();
        let names = names(&checked);
        let mut out = Analysis { program, tree, checker, checked, findings, needs, names };
        for (alias, module) in out.modules() {
            let plain = module.types.iter().filter(|(_, vars, _)| vars.is_empty());
            out.names.extend(plain.map(|(name, _, ty)| (ty.clone(), format!("{alias}.{name}"))));
        }
        Ok(out)
    }

    pub fn pretty(&self, ty: &Ty) -> String {
        let named = |t: &Ty| self.names.iter().find(|(known, _)| known == t).map(|(_, name)| name.clone());
        algebra::pretty(ty, &named)
    }

    pub fn loader(&self) -> &Rc<Loader> {
        self.checker.loader()
    }

    /// The names of the packages and files this program uses, and what each is.
    pub fn modules(&self) -> Vec<(String, Rc<monty_check::Module>)> {
        let used = |s: &Stmt| match &s.kind {
            StmtKind::Use { path, alias } => {
                let key = self.checked.uses.get(path.as_str())?;
                Some((alias.clone(), self.loader().module(key)?))
            }
            _ => None,
        };
        self.tree.iter().filter_map(used).collect()
    }
}

/// What each type is called in a program. The first name for one is the one
/// its author would use.
pub fn names(checked: &Checked) -> Vec<(Ty, String)> {
    let declared = checked.occs.iter().filter(|o| o.kind == OccKind::Type && (o.line, o.col) == (o.def_line, o.def_col));
    let mut names: Vec<(Ty, String)> = declared.map(|o| (o.ty.clone(), o.name.to_string())).collect();
    for o in &checked.occs {
        if let Type::Module(m) = &*o.ty {
            if !m.name.contains("probe__") {
                names.push((o.ty.clone(), o.name.to_string()));
            }
        }
    }
    names
}

/// Stands for an expression whose type is wanted. A function given no type
/// for its parameter takes the one it is called with.
const PROBE: &str = "probe__";

/// The most brackets a repair tries to close on its own.
const DEEPEST: usize = 12;

/// Swaps `start..end` for `with` and finds a way to make the whole parse.
/// The code around a cursor is seldom finished, so this gives up more of what
/// follows with each attempt.
fn repair(world: &World, program: &Program, reading: &Reading, start: usize, end: usize, with: &str) -> Option<Analysis> {
    let before = program.text(0, start) + with;
    let rest = program.text(end, program.chars.len());
    let below = rest.find('\n').map_or("", |i| &rest[i..]);
    let mut attempts = vec![format!("{before}{rest}")];
    for count in 0..=reading.open.len().min(DEEPEST) {
        let closed = format!("{before}{}", reading.closers(count));
        attempts.push(format!("{closed}{below}"));
        attempts.push(format!("{closed} {{}}{below}"));
    }
    let closed = format!("{before}{}", reading.closers(reading.open.len()));
    attempts.push(closed);
    // An unfinished `if` or `for` inside a function wants its own block
    // before the function's brace.
    let blocks = reading.open.iter().rev().take_while(|(c, _)| *c != '{').count();
    let inner = reading.closers(blocks);
    let outer: String = reading.closers(reading.open.len()).chars().skip(blocks).collect();
    attempts.push(format!("{before}{inner} {{}}{outer}"));
    let source = attempts.into_iter().find(|s| monty_derive::parse(s).is_ok())?;
    Analysis::of(world, program.with(source)).ok()
}

pub struct Probed {
    pub analysis: Analysis,
    pub ty: Ty,
}

/// The type of the expression in `asked`, once it has taken the place of
/// everything in `whole`.
pub fn probe(world: &World, program: &Program, asked: Range<usize>, whole: Range<usize>) -> Option<Probed> {
    let expression = program.text(asked.start, asked.end);
    let reading = read(&program.chars[..whole.start]);
    let asked = format!("(fn({PROBE}) => {PROBE})({expression})");
    let analysis = repair(world, program, &reading, whole.start, whole.end, &asked)?;
    let found = analysis.checked.occs.iter().find(|o| &*o.name == PROBE);
    let ty = found.map(|o| o.ty.clone()).filter(|t| !matches!(**t, Type::Var(_)))?;
    Some(Probed { analysis, ty })
}

/// What a hole at `start..end` would see.
pub fn scope(world: &World, program: &Program, start: usize, end: usize) -> Option<(Analysis, HoleFact)> {
    let reading = read(&program.chars[..start]);
    let analysis = repair(world, program, &reading, start, end, "?")?;
    let (line, col) = analysis.program.place(start);
    let hole = analysis.checked.holes.iter().find(|h| (h.pos.line, h.pos.col) == (line, col))?.clone();
    Some((analysis, hole))
}

/// The name of the module a derive wrote, or None for a package or a file.
pub fn derived(analysis: &Analysis, key: &Name) -> Option<(Block, Pos, Option<Rc<monty_check::Module>>)> {
    let (home, name) = key.rsplit_once("::").unwrap_or(("", key));
    let owner = if home.is_empty() { None } else { Some(analysis.loader().module(home)?) };
    let tree: &[Stmt] = owner.as_ref().map_or(&analysis.tree, |m| &m.tree);
    let found = tree.iter().find_map(|s| match &s.kind {
        StmtKind::Module { name: n, body } if n == name => Some((body.clone(), s.pos)),
        _ => None,
    })?;
    Some((found.0, found.1, owner))
}
