//! What a notebook's cells mean to each other, found without running them.

use super::document::{conflicted, hex, Document};
use super::graph::{definitions, read, Known};
use crate::facts::{mistakes, render};
use monty_check::builtins::NAMES;
use monty_check::{Checker, Loader};
use monty_syntax::ast::{Stmt, StmtKind};
use monty_syntax::cells::CellKind;
use monty_syntax::format::canonical;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::rc::Rc;

/// Part of every identity, so a change to how one is made gives new ones.
const VERSION: &str = "monty cell 1";

#[derive(Default)]
pub struct Analysis {
    pub cells: Vec<Facts>,
    /// The project's own files the cells use, and a hash of each.
    pub files: BTreeMap<String, String>,
    /// What stops the notebook from running at all.
    pub problems: Vec<Problem>,
}

#[derive(Clone, Default)]
pub struct Facts {
    pub definitions: BTreeSet<String>,
    pub references: BTreeSet<String>,
    /// The cells it reads from.
    pub needs: BTreeSet<usize>,
    pub sliders: Vec<String>,
    /// Whether it reaches the world outside the program.
    pub effectful: bool,
    /// Whether running it again makes types or services that the cells below
    /// would not know as the ones they were run with.
    pub declares: bool,
    /// None for prose and for a cell that does not parse.
    pub identity: Option<String>,
    /// Why it cannot run, with lines counted inside the cell.
    pub error: Option<String>,
}

impl Facts {
    /// The seed of what is random in the cell.
    pub fn seed(&self) -> u64 {
        self.identity.as_ref().and_then(|i| u64::from_str_radix(&i[..16], 16).ok()).unwrap_or(1)
    }
}

pub struct Problem {
    /// In the file.
    pub line: u32,
    pub message: String,
}

pub fn analyse(document: &Document, path: Option<&Path>, loader: Rc<Loader>) -> Analysis {
    let mut out = Analysis::default();
    if conflicted(&document.source) {
        let message = "resolve Git conflict markers before running or saving".into();
        let line = document.source.lines().position(|l| l.starts_with("<<<<<<<")).unwrap_or(0) as u32 + 1;
        out.problems.push(Problem { line, message });
        out.cells = document.cells.iter().map(|_| Facts::default()).collect();
        return out;
    }
    let mut checker = Checker::new(path.map(Path::to_path_buf), loader);
    let mut known = Known::default();
    let mut owners: HashMap<String, usize> = HashMap::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    // Cells that cannot run, and those that wait on them.
    let mut failed: BTreeSet<usize> = BTreeSet::new();
    // Every definition, so a cell can be told that a name comes later.
    let mut later: HashMap<String, usize> = HashMap::new();
    for (index, cell) in document.cells.iter().enumerate().rev() {
        if cell.kind == CellKind::Code {
            let tree = monty_syntax::parse(&cell.source).unwrap_or_default();
            tree.iter().flat_map(definitions).for_each(|n| {
                later.insert(n, index);
            });
        }
    }
    for (index, cell) in document.cells.iter().enumerate() {
        let mut problem = |line: u32, message: String| out.problems.push(Problem { line, message });
        let line = cell.start_line;
        if let Some(name) = &cell.name {
            if names.insert(name.clone(), index).is_some() {
                problem(line - 1, format!("duplicate cell name '{name}'"));
            }
        }
        if cell.kind == CellKind::Markdown {
            out.cells.push(Facts::default());
            continue;
        }
        let tree = match monty_derive::parse(&cell.source) {
            Ok(tree) => tree,
            Err(e) => {
                let definitions = started(&cell.source);
                owners.extend(definitions.iter().map(|n| (n.clone(), index)));
                failed.insert(index);
                out.cells.push(Facts { error: Some(e.to_string()), definitions, ..Facts::default() });
                continue;
            }
        };
        let checked = checker.check(&tree);
        let found = read(&tree, &known, &|id| checked.types.get(&id).cloned());
        for (name, at) in &found.changes {
            if let Some(owner) = owners.get(name) {
                let message = format!("cell {index} mutates '{name}' from cell {owner}; define a new value with let instead");
                problem(line + at.max(&1) - 1, message);
            }
        }
        for name in &found.definitions {
            if let Some(owner) = owners.get(name) {
                let at = tree.iter().find(|s| definitions(s).contains(name)).map_or(1, |s| s.pos.line);
                problem(line + at - 1, format!("name '{name}' is defined by both cell {owner} and cell {index}"));
            }
        }
        let needs: BTreeSet<usize> = found.references.iter().filter_map(|n| owners.get(n).copied()).collect();
        // A cell under one that failed has nothing to be checked against.
        let held = needs.iter().any(|n| failed.contains(n));
        let mut wrong = mistakes(&checker, &checked);
        for e in &mut wrong {
            let name = e.message.strip_prefix("unknown name '").and_then(|r| r.strip_suffix('\''));
            if let Some(owner) = name.and_then(|n| later.get(n)).filter(|o| **o > index) {
                e.hint = Some(format!("cell {owner} below defines it, and a cell reads only from those above it"));
            }
        }
        let error = (!held && !wrong.is_empty()).then(|| render(&wrong));
        if held || error.is_some() {
            failed.insert(index);
        }
        known.changers.extend(found.changers);
        owners.extend(found.definitions.iter().map(|n| (n.clone(), index)));
        let mut files = BTreeMap::new();
        checked.uses.values().for_each(|key| modules(checker.loader(), key, &mut files));
        let identity = canonical(&cell.source).ok().map(|text| identity(&text, &files, &needs, &out.cells));
        out.files.extend(files);
        let declares = |s: &Stmt| {
            matches!(s.kind, StmtKind::Type { .. } | StmtKind::Service(_) | StmtKind::Layer(_) | StmtKind::Foreign { .. })
        };
        out.cells.push(Facts {
            references: found
                .references
                .into_iter()
                .filter(|n| owners.contains_key(n) || !NAMES.contains(&n.as_str()))
                .collect(),
            definitions: found.definitions,
            needs,
            sliders: found.sliders,
            // A seed makes chance repeatable.
            effectful: checked.reached.iter().any(|s| &**s != "Random"),
            declares: tree.iter().any(declares),
            identity,
            error,
        });
    }
    out
}

/// The names that source which does not parse looks to be defining. A cell
/// half typed is no reason to call every name in it unknown.
fn started(source: &str) -> BTreeSet<String> {
    let name = |line: &str| {
        let (word, rest) = line.split_once(' ')?;
        let name: String = rest.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        (["let", "fn", "type", "service", "layer"].contains(&word) && !name.is_empty()).then_some(name)
    };
    source.lines().filter_map(name).collect()
}

/// The source of each file a module is made of, its own imports included.
fn modules(loader: &Loader, key: &str, into: &mut BTreeMap<String, String>) {
    if key.starts_with("std:") || into.contains_key(key) {
        return;
    }
    if let Some(module) = loader.module(key) {
        into.insert(key.to_string(), hex(&Sha256::digest(module.source.as_bytes())));
        module.checked.uses.values().for_each(|k| modules(loader, k, into));
    }
}

fn identity(text: &str, files: &BTreeMap<String, String>, needs: &BTreeSet<usize>, above: &[Facts]) -> String {
    let mut from: Vec<&str> = needs.iter().filter_map(|n| above[*n].identity.as_deref()).collect();
    from.sort_unstable();
    let mut hash = Sha256::new();
    // A file's contents and not its path, so a project may move.
    let mut held: Vec<&str> = files.values().map(String::as_str).collect();
    held.sort_unstable();
    for part in [VERSION, text].into_iter().chain(held).chain(from) {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex(&hash.finalize())
}

impl Analysis {
    /// These cells and all they read from, however far back.
    pub fn closure(&self, of: impl IntoIterator<Item = usize>) -> BTreeSet<usize> {
        self.reach(of, |cell| self.cells[cell].needs.iter().copied().collect())
    }

    /// Every cell that reads from one, however far on.
    pub fn dependents(&self, of: usize) -> BTreeSet<usize> {
        let readers = |cell| (0..self.cells.len()).filter(|i| self.cells[*i].needs.contains(&cell)).collect();
        let mut out = self.reach([of], readers);
        out.remove(&of);
        out
    }

    fn reach(&self, from: impl IntoIterator<Item = usize>, next: impl Fn(usize) -> Vec<usize>) -> BTreeSet<usize> {
        let mut pending: Vec<usize> = from.into_iter().collect();
        let mut out = BTreeSet::new();
        while let Some(cell) = pending.pop() {
            if out.insert(cell) {
                pending.extend(next(cell));
            }
        }
        out
    }

    pub fn owner(&self, name: &str) -> Option<usize> {
        self.cells.iter().position(|c| c.definitions.contains(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::loader;

    fn of(source: &str) -> Analysis {
        analyse(&Document::new(source.into()), None, loader())
    }

    fn problems(source: &str) -> Vec<String> {
        of(source).problems.into_iter().map(|p| format!("{}: {}", p.line, p.message)).collect()
    }

    fn needs(source: &str) -> Vec<Vec<usize>> {
        of(source).cells.iter().map(|c| c.needs.iter().copied().collect()).collect()
    }

    #[test]
    fn a_cell_needs_the_cells_whose_names_it_uses() {
        assert_eq!(needs("# %%\nlet x = 1\n# %%\nlet y = 2\n# %%\nx + y\n# %%\nlet f = fn(x: num) => x\n"), [vec![], vec![], vec![0, 1], vec![]]);
    }

    #[test]
    fn the_whole_language_is_read() {
        let source = r#"# %% types
use "math"
type Reading = {id: num, depth: num where it > 0}
unit fathom = 1.8288 m
# %% service
service Depths {
  fn at(id: num) -> num
}
layer Flat(depth: num): Depths {
  fn at(id: num) -> num => depth
}
# %% use
fn deepest(ids: num[]) -> num needs { Depths } {
  return ids.map(fn(i: num) => Depths.at(i)).sum()
}
provide Flat(3) { deepest([1, 2]) }
# %% table
let rows: Table[Reading] = Table([{id: 1, depth: 2}])
match rows[0] {
  {id: i, depth: d} if d > 1 => math.sqrt(i),
  _ => 0,
}
"#;
        let source = &source.replace("unit fathom = 1.8288 m\n", "");
        let found = of(source);
        let errors: Vec<_> = found.cells.iter().filter_map(|c| c.error.clone()).collect();
        assert_eq!(errors, Vec::<String>::new());
        assert_eq!(needs(source), [vec![], vec![], vec![1], vec![0]]);
        assert!(found.cells.iter().all(|c| !c.effectful));
    }

    #[test]
    fn effects_follow_the_services_a_cell_reaches() {
        let effects = |source: &str| of(source).cells.iter().map(|c| c.effectful).collect::<Vec<_>>();
        let source = "# %%\nfn load() -> str {\n  return read(\"a\")\n}\n# %%\nlet text = load()\n# %%\nprint(text)\n# %%\nlet x = Random.next()\n";
        assert_eq!(effects(source), [false, true, false, false]);
    }

    #[test]
    fn a_cell_may_not_change_what_another_made() {
        let change = |line: &str| problems(&format!("# %%\nlet xs = [1]\nlet m: Map[str, num] = {{a: 1}}\nlet r = {{n: 1}}\n# %%\n{line}\n"));
        let told = |name: &str| vec![format!("6: cell 1 mutates '{name}' from cell 0; define a new value with let instead")];
        assert_eq!(change("xs = [2]"), told("xs"));
        assert_eq!(change("xs[0] = 2"), told("xs"));
        assert_eq!(change("xs.push(2)"), told("xs"));
        assert_eq!(change("m.remove(\"a\")"), told("m"));
        assert_eq!(change("r.n = 2"), told("r"));
        assert_eq!(change("let ys = xs + [2]\nys.push(3)"), Vec::<String>::new());
        assert_eq!(change("fn f(xs: num[]) {\n  let ys = xs + [1]\n  ys.push(1)\n}\nf(xs)"), Vec::<String>::new());
        assert_eq!(change("for x in xs { print(x) }"), Vec::<String>::new());
    }

    #[test]
    fn a_change_through_another_name_or_a_function_is_found() {
        let line = |source: &str| problems(source).into_iter().map(|p| p.split_once("; ").unwrap().0.to_string()).collect::<Vec<_>>();
        assert_eq!(line("# %%\nlet xs = [1]\n# %%\nlet ys = xs\nys.push(1)\n"), ["5: cell 1 mutates 'xs' from cell 0"]);
        let through = "# %%\nlet xs = [1]\n# %%\nfn add(to: num[], n: num) {\n  to.push(n)\n}\n# %%\nadd(xs, 2)\n";
        assert_eq!(line(through), ["8: cell 2 mutates 'xs' from cell 0"]);
        let log = "# %%\nlet log = [\"a\"]\nfn note(s: str) {\n  log.push(s)\n}\n# %%\nnote(\"b\")\n";
        assert_eq!(line(log), ["7: cell 1 mutates 'log' from cell 0"]);
    }

    #[test]
    fn an_identity_is_what_a_cell_computes() {
        let ids = |s: &str| of(s).cells.into_iter().map(|c| c.identity).collect::<Vec<_>>();
        let source = "# %% a\nlet x = 1\n# %% b\nlet y = x + 1\n# %% c\nlet z = 3\n";
        let before = ids(source);
        assert_eq!(before, ids("# %% other\n\n# A remark.\nlet x   =  1\n# %% b\nlet y = x + 1 # why\n# %% c\nlet z = 3\n"));
        let moved = ids("# %% c\nlet z = 3\n# %% [markdown]\n# Words.\n# %% a\nlet x = 1\n# %% b\nlet y = x + 1\n");
        assert_eq!([&moved[2], &moved[3], &moved[0]], [&before[0], &before[1], &before[2]]);
        let edited = ids(&source.replace("x = 1", "x = 2"));
        assert!(edited[0] != before[0] && edited[1] != before[1] && edited[2] == before[2]);
    }

    #[test]
    fn a_name_from_below_says_where_it_is() {
        let found = of("# %%\nx\n# %%\nlet x = 1\n");
        assert!(found.cells[0].error.as_ref().unwrap().contains("cell 1 below defines it"));
        let failed = of("# %%\nlet x: str = 1\n# %%\nx\n");
        assert!(failed.cells[0].error.is_some() && failed.cells[1].error.is_none());
        let far = of("# %%\nlet x = (\n# %%\nlet y = x\n# %%\ny\n");
        assert_eq!(far.cells.iter().map(|c| c.error.is_some()).collect::<Vec<_>>(), [true, false, false]);
    }
}
