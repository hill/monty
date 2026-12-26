//! Running monty source: files, sessions and tests.

use crate::code::{Closure, Globals, Proto};
use crate::compile::{compile, TestCode};
use crate::machine::{timed, Machine, LINELESS};
use crate::media::Event;
use crate::module::Namespace;
use crate::native::Package;
use crate::types::TypeEnv;
use crate::{Error, Value};
use monty_check::{Checked, Checker, Diag, Loader};
use monty_syntax::ast::Stmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// Why a program did not finish.
#[derive(Debug)]
pub enum Stop {
    /// The checker refused it, and nothing ran.
    Check(Vec<Diag>),
    Error(Error),
    Interrupted,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Check(diags) => {
                for (i, d) in diags.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "error (line {}, col {}): {}", d.line, d.col, d.message)?;
                    if let Some(hint) = &d.hint {
                        write!(f, "\n  try: {hint}")?;
                    }
                }
                Ok(())
            }
            Stop::Error(e) => e.fmt(f),
            Stop::Interrupted => f.write_str("interrupted"),
        }
    }
}

type Run<T> = std::result::Result<T, Stop>;

/// A test block, found but not run.
pub struct Test {
    pub name: String,
    pub line: u32,
    cases: Option<Rc<Proto>>,
    run: Rc<Proto>,
}

impl From<TestCode> for Test {
    fn from(t: TestCode) -> Test {
        Test { name: t.name, line: t.line, cases: t.cases, run: t.run }
    }
}

pub enum Cases {
    /// The test runs once.
    One,
    Each(Vec<Value>),
    /// Samples of a distribution, which are one test between them.
    Drawn(Vec<Value>),
}

/// See `Program::snapshot`.
pub struct Snapshot {
    values: Vec<(Rc<str>, Value)>,
    types: crate::types::Declared,
}

/// How many samples a test over a distribution runs.
const DRAWN: usize = 100;

/// One file, or a session whose entries share their names.
pub struct Program {
    machine: Machine,
    checker: Checker,
    globals: Rc<Globals>,
    types: Rc<TypeEnv>,
    limit: Option<Duration>,
}

impl Program {
    /// `path` is the file, which its `use` paths are relative to. A session
    /// has none.
    pub fn new(path: Option<PathBuf>, packages: &'static [&'static Package]) -> Program {
        let loader = Loader::new(packages.iter().map(|p| (p.name, p.source)));
        let machine = Machine::new(loader.clone(), packages);
        let checker = match &path {
            Some(_) => Checker::new(path.clone(), loader),
            None => Checker::session(None, loader),
        };
        Program {
            machine,
            checker,
            globals: Globals::new("", path),
            types: Rc::default(),
            limit: None,
        }
    }

    /// A program that is the source of a package in the binary, so that its
    /// own tests reach its native functions.
    pub fn shipped(name: &str, packages: &'static [&'static Package]) -> Program {
        let loader = Loader::new(packages.iter().map(|p| (p.name, p.source)));
        Program {
            machine: Machine::new(loader.clone(), packages),
            checker: Checker::shipped(name, loader),
            globals: Globals::new(&format!("std:{name}"), None),
            types: Rc::default(),
            limit: None,
        }
    }

    pub fn checker(&self) -> &Checker {
        &self.checker
    }

    pub fn machine(&mut self) -> &mut Machine {
        &mut self.machine
    }

    /// What `Proc.args()` answers.
    pub fn set_args(&mut self, args: Vec<String>) {
        self.machine.args = args;
    }

    /// Checks and runs source. The value is the trailing expression's, or
    /// None when there is none to show.
    pub fn run(&mut self, source: &str) -> Run<Option<Value>> {
        let tree = monty_derive::parse(source).map_err(Stop::Error)?;
        self.go(&tree, false).map(|(v, _)| v)
    }

    /// The same for one entry of a session, which reaches a package by
    /// naming it.
    pub fn enter(&mut self, source: &str) -> Run<Option<Value>> {
        let tree = monty_derive::parse(source).map_err(Stop::Error)?;
        for name in self.checker.autouse(&tree) {
            self.run(&format!("use \"{name}\""))?;
        }
        self.go(&tree, false).map(|(v, _)| v)
    }

    /// Runs a file and gives its test blocks, in order.
    pub fn load_tests(&mut self, source: &str) -> Run<Vec<Test>> {
        let tree = monty_derive::parse(source).map_err(Stop::Error)?;
        self.go(&tree, true).map(|(_, tests)| tests)
    }

    fn go(&mut self, tree: &[Stmt], tests: bool) -> Run<(Option<Value>, Vec<Test>)> {
        let checked = self.checker.check(tree);
        if !checked.diags.is_empty() {
            return Err(Stop::Check(checked.diags));
        }
        self.execute(tree, &checked, tests)
    }

    /// Runs a tree somebody else checked, or nobody. Every instruction has a
    /// form that asks the value what it is.
    pub fn execute(&mut self, tree: &[Stmt], checked: &Checked, tests: bool) -> Run<(Option<Value>, Vec<Test>)> {
        let unit = compile(tree, checked, &self.globals, &self.types, tests, &mut self.machine).map_err(Stop::Error)?;
        let value = self.call(&unit.main, &[])?;
        let value = (!matches!(value, Value::Nil)).then_some(value);
        Ok((value, unit.tests.into_iter().map(Test::from).collect()))
    }

    fn call(&mut self, proto: &Rc<Proto>, args: &[Value]) -> Run<Value> {
        let f = Value::Fn(Closure::plain(proto.clone()));
        let result = match self.limit {
            Some(limit) => timed(limit, || self.machine.call_value(&f, args)),
            None => self.machine.call_value(&f, args),
        };
        let interrupted = self.machine.take_interrupt();
        result.map_err(|mut e| {
            if interrupted {
                return Stop::Interrupted;
            }
            if e.line == LINELESS {
                e.line = 0;
            }
            Stop::Error(e)
        })
    }

    pub fn cases(&mut self, test: &Test) -> Run<Cases> {
        let Some(code) = &test.cases else { return Ok(Cases::One) };
        let v = self.call(code, &[])?;
        Ok(match &v {
            Value::Dist(d) => {
                let mut samples = self.machine.sample_values(d);
                samples.truncate(DRAWN);
                Cases::Drawn(samples)
            }
            Value::Table(t) => {
                let t = t.borrow();
                Cases::Each((0..t.len()).map(|i| t.row(i)).collect())
            }
            Value::Col(c) => Cases::Each(c.iter().collect()),
            v => match v.to_values() {
                Ok(items) => Cases::Each(items),
                Err(_) => {
                    let shown = self.machine.pretty(v);
                    let text = format!("a test's cases are a list or a distribution, got {shown}");
                    return Err(Stop::Error(Error::new(text, test.line)));
                }
            },
        })
    }

    /// Runs a test, with its `before` and `after` blocks round it.
    pub fn test(&mut self, test: &Test, case: Option<&Value>) -> Run<()> {
        self.call(&test.run, &[case.cloned().unwrap_or(Value::Nil)]).map(|_| ())
    }

    /// The samples smaller than `case`, smallest first. Each came out of the
    /// same distribution, so each keeps the constraints of its type.
    pub fn smaller(&self, case: &Value, drawn: &[Value]) -> Vec<Value> {
        let limit = size(case);
        let sized = drawn.iter().map(|v| (size(v), v.clone()));
        let mut out: Vec<(f64, Value)> = sized.filter(|(s, _)| *s < limit).collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, v)| v).collect()
    }

    /// Names the program gave a value, with those of the packages in use.
    pub fn names(&self) -> Vec<Rc<str>> {
        self.globals.own_names()
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        self.globals.lookup(name)
    }

    /// What may follow a dot after a name: a record's fields, a table's
    /// columns or a module's exports.
    pub fn members(&self, name: &str) -> Vec<Rc<str>> {
        match self.get(name) {
            Some(Value::Record(r)) => r.shape.names.clone(),
            Some(Value::Table(t)) => t.borrow().shape.names.clone(),
            Some(v) => match v.downcast::<Namespace>() {
                Ok(m) => m.module.globals.own_names().into_iter().filter(|n| !n.starts_with('_')).collect(),
                Err(_) => vec![],
            },
            None => vec![],
        }
    }

    /// Takes back what these names were given.
    pub fn forget(&mut self, names: &[String]) {
        names.iter().for_each(|n| self.globals.clear(n));
        self.types.forget(names);
    }

    /// The names a session has, to go back to after an entry that is not to
    /// leave a trace. A value an entry changes in place stays changed.
    pub fn snapshot(&self) -> Snapshot {
        let values = self.globals.names.borrow().iter().map(|(n, slot)| (n.clone(), self.globals.get(*slot))).collect();
        Snapshot { values, types: self.types.snapshot() }
    }

    pub fn go_back(&mut self, to: Snapshot) {
        let names: Vec<Rc<str>> = self.globals.names.borrow().keys().cloned().collect();
        names.iter().skip(to.values.len()).for_each(|n| self.globals.clear(n));
        for (slot, (_, v)) in to.values.into_iter().enumerate() {
            self.globals.set(slot as u32, v);
        }
        self.types.go_back(to.types);
    }

    /// Draws every distribution a name leads to, so that its samples come from
    /// the seed it was made under whatever uses it first.
    pub fn draw(&mut self, name: &str) {
        if let Some(v) = self.get(name) {
            self.machine.settle(&v);
        }
    }

    pub fn seed(&mut self, seed: u64) {
        self.machine.seed(seed);
    }

    /// How long each later run of a file, a test or a test's cases may take.
    /// One that takes longer fails at the line it had reached.
    pub fn limit(&mut self, limit: Option<Duration>) {
        self.limit = limit;
    }

    /// A value as a prompt shows it, over as many lines as it needs.
    pub fn present(&mut self, v: &Value) -> String {
        self.machine.present(v)
    }

    /// What the host's models answered since the last call, in order.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.machine.events.drain(..).collect()
    }

    /// Runs `f` with everything it prints collected.
    pub fn captured<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (T, String) {
        self.machine.begin_capture();
        let out = f(self);
        (out, self.machine.end_capture())
    }
}

/// How much there is to read in a value.
fn size(v: &Value) -> f64 {
    match v {
        Value::Num(n) | Value::Dur(n) => n.abs(),
        Value::Str(s) => s.len() as f64,
        Value::Bool(b) => f64::from(*b),
        Value::Tuple(t) => t.iter().map(size).sum(),
        Value::Record(r) => r.values.borrow().iter().map(size).sum(),
        Value::List(l) => {
            let items = l.borrow().to_values();
            items.len() as f64 + items.iter().map(size).sum::<f64>()
        }
        _ => 0.0,
    }
}
