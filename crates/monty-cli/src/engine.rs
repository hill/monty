//! What the commands need of the machine. Nothing else in this crate runs a
//! program.

use crate::facts::{main_line, mistakes, render, MAIN};
use monty_check::{signatures, Checked, Checker, Ty};
use crate::notebook::graph::{definitions, slider};
use monty_syntax::ast::{Expr, ExprKind, NodeId, Stmt, StmtKind};
use monty_vm::Program;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

pub use monty_vm::{interrupt, Cases, Event, Shown, Slider, Test, Value};

/// What running one notebook cell gave.
pub struct Ran {
    pub printed: String,
    pub result: Result<Option<Shown>, Stop>,
    pub sliders: Vec<Slider>,
    /// The models it asked.
    pub operations: Vec<Event>,
}

pub enum Stop {
    /// Rendered, with its line and hint.
    Error(String),
    Interrupted,
}

impl From<monty_vm::Stop> for Stop {
    fn from(stop: monty_vm::Stop) -> Stop {
        match stop {
            monty_vm::Stop::Interrupted => Stop::Interrupted,
            other => Stop::Error(other.to_string()),
        }
    }
}

impl From<Stop> for String {
    fn from(stop: Stop) -> String {
        match stop {
            Stop::Error(message) => message,
            Stop::Interrupted => "interrupted".to_string(),
        }
    }
}

/// A program and the checker its entries go through. The checker reads what
/// a derive writes, and shares the program's loader so that both mean the
/// same module by a key.
pub struct Engine {
    program: Program,
    checker: Checker,
}

impl Engine {
    /// A file, whose imports are all written down.
    pub fn file(path: &Path) -> Self {
        let path = Some(path.to_path_buf());
        let program = Program::new(path.clone(), monty_std::PACKAGES);
        let checker = Checker::new(path, program.checker().loader().clone());
        Engine { program, checker }
    }

    /// The source of a package in the binary.
    pub fn shipped(name: &str) -> Self {
        let program = Program::shipped(name, monty_std::PACKAGES);
        let checker = Checker::shipped(name, program.checker().loader().clone());
        Engine { program, checker }
    }

    /// A session, which grows an entry at a time.
    pub fn entry() -> Self {
        let program = Program::new(None, monty_std::PACKAGES);
        let checker = Checker::session(None, program.checker().loader().clone());
        Engine { program, checker }
    }

    pub fn set_args(&mut self, args: &[String]) {
        self.program.set_args(args.to_vec());
        monty_std::sys::set_args(args.to_vec());
    }

    /// Runs source, and gives its trailing value as a prompt shows it.
    pub fn run(&mut self, source: &str) -> Result<Option<String>, Stop> {
        let tree = parse(source)?;
        let (value, _) = self.go(&tree, false)?;
        Ok(value.map(|v| self.program.present(&v)))
    }

    /// Runs a file, and then its `main` if it has one.
    pub fn start(&mut self, source: &str) -> Result<Option<String>, Stop> {
        let shown = self.run(source)?;
        if main_line(&parse(source)?).is_none() {
            return Ok(shown);
        }
        self.run(MAIN)
    }

    /// The same as `run` for an entry, which reaches a package by naming it.
    pub fn enter(&mut self, source: &str) -> Result<Option<String>, Stop> {
        for name in self.checker.autouse(&parse(source)?) {
            self.run(&format!("use \"{name}\""))?;
        }
        self.run(source)
    }

    /// Forgets an interrupt that came while nothing ran.
    pub fn settle(&mut self) {
        self.program.machine().take_interrupt();
    }

    /// Runs a notebook cell under its seed, with its sliders where a reader
    /// left them. The names it defined are drawn before it ends, so that what
    /// a later cell does with them cannot change their samples.
    pub fn cell(&mut self, source: &str, seed: u64, moved: &BTreeMap<String, f64>) -> Ran {
        let mut names: Vec<String> = Vec::new();
        let (result, printed) = self.captured(|e| {
            let tree = parse(source)?;
            names = tree.iter().flat_map(definitions).collect();
            let checked = e.checked(&tree)?;
            e.seed(seed);
            e.program.machine().move_sliders(moved.iter().map(|(k, v)| (k.clone(), *v)));
            let (value, _) = e.program.execute(&bound(tree), &checked, false)?;
            names.iter().for_each(|n| e.program.draw(n));
            Ok(value.map(|v| e.program.machine().show(&v)))
        });
        if result.is_err() {
            self.forget(&names);
        }
        Ran { printed, result, sliders: self.program.machine().take_sliders(), operations: self.program.take_events() }
    }

    /// Runs source against the names a notebook has, and takes back whatever
    /// it declared.
    pub fn aside(&mut self, source: &str) -> Ran {
        let (names, types) = (self.program.snapshot(), self.checker.snapshot());
        let (result, printed) = self.captured(|e| {
            for name in e.checker.autouse(&parse(source)?) {
                e.run(&format!("use \"{name}\""))?;
            }
            let (value, _) = e.go(&parse(source)?, false)?;
            Ok(value.map(|v| e.program.machine().show(&v)))
        });
        self.program.go_back(names);
        self.checker.go_back(types);
        Ran { printed, result, sliders: vec![], operations: self.program.take_events() }
    }

    /// The type of each expression in an entry that nobody has run.
    pub fn types_in(&mut self, tree: &[Stmt]) -> impl Fn(NodeId) -> Option<Ty> {
        let before = self.checker.snapshot();
        let checked = self.checker.check(tree);
        self.checker.go_back(before);
        move |id| checked.types.get(&id).cloned()
    }

    pub fn forget(&mut self, names: &[String]) {
        self.program.forget(names);
        self.checker.forget(names);
    }

    fn checked(&mut self, tree: &[Stmt]) -> Result<Checked, Stop> {
        let checked = self.checker.check(tree);
        if checked.diags.is_empty() {
            return Ok(checked);
        }
        Err(Stop::Error(render(&mistakes(&self.checker, &checked))))
    }

    fn go(&mut self, tree: &[Stmt], tests: bool) -> Result<(Option<Value>, Vec<Test>), Stop> {
        let checked = self.checked(tree)?;
        // An interrupt that came while nothing ran is not for this program.
        self.program.machine().take_interrupt();
        Ok(self.program.execute(tree, &checked, tests)?)
    }

    pub fn load_tests(&mut self, source: &str) -> Result<Vec<Test>, String> {
        let tree = parse(source)?;
        Ok(self.go(&tree, true)?.1)
    }

    pub fn cases(&mut self, test: &Test) -> Result<Cases, String> {
        self.program.cases(test).map_err(|e| e.to_string())
    }

    pub fn test(&mut self, test: &Test, case: Option<&Value>) -> Result<(), String> {
        // The compiled test always takes a case, whether or not it reads one.
        self.program.test(test, Some(case.unwrap_or(&Value::Nil))).map_err(|e| e.to_string())
    }

    /// The samples that are smaller than `case`, smallest first.
    pub fn smaller(&self, case: &Value, drawn: &[Value]) -> Vec<Value> {
        self.program.smaller(case, drawn)
    }

    pub fn show(&mut self, value: &Value) -> String {
        self.program.present(value)
    }

    /// How long each test, or each file as it loads, may take.
    pub fn limit(&mut self, limit: Option<Duration>) {
        self.program.limit(limit);
    }

    pub fn seed(&mut self, seed: u64) {
        self.program.seed(seed);
    }

    /// Runs `f` with everything it prints collected.
    pub fn captured<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (T, String) {
        self.program.machine().begin_capture();
        let out = f(self);
        (out, self.program.machine().end_capture())
    }

    pub fn names(&self) -> Vec<String> {
        let builtins = monty_check::builtins::NAMES.iter().map(|n| n.to_string());
        self.program.names().iter().map(|n| n.to_string()).chain(builtins).collect()
    }

    /// What may follow a dot after a name.
    pub fn members(&self, owner: &str) -> Vec<String> {
        let fields = self.program.members(owner);
        if !fields.is_empty() {
            return fields.iter().map(|n| n.to_string()).collect();
        }
        let ty = self.checker.type_of(owner).map(|t| self.checker.pretty(&t)).unwrap_or_default();
        let head = ty.split('[').next().unwrap_or_default();
        let receiver = |key: &str| if ty.ends_with("[]") { key == "T[]" } else { key.split('[').next() == Some(head) };
        let all = signatures::table().all();
        let known = all.iter().any(|s| receiver(s.key));
        all.iter().filter(|s| !known || receiver(s.key)).map(|s| s.name.to_string()).collect()
    }
}

/// Tells each slider the name it is bound to, which is how a notebook knows
/// one from another.
fn bound(mut tree: Vec<Stmt>) -> Vec<Stmt> {
    for (i, s) in tree.iter_mut().enumerate() {
        let Some(name) = slider(s).map(|(name, _)| name.to_string()) else { continue };
        if let StmtKind::Let { value: Expr { pos, kind: ExprKind::Call(_, args), .. }, .. } = &mut s.kind {
            // Ids count up from 0, so these are nobody's.
            args.named.push(("binding".into(), Expr { id: NodeId::MAX - i as u32, pos: *pos, kind: ExprKind::Str(name) }));
        }
    }
    tree
}

fn parse(source: &str) -> Result<Vec<Stmt>, Stop> {
    monty_derive::parse(source).map_err(|e| Stop::Error(e.to_string()))
}
