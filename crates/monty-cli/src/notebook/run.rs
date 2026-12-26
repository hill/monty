//! Running cells.
//!
//! Values cannot leave the thread that made them, so one thread keeps the
//! engine and takes jobs, and any other may read the book meanwhile.

use super::book::{Book, Live, Output, Result as Outcome};
use super::graph::{read, Known};
use crate::engine::{self, Engine, Ran, Stop};
use crate::interrupt;
use monty_vm::{Rich, Shown};
use monty_syntax::ast::{ExprKind, StmtKind};
use monty_syntax::cells::CellKind;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub enum Job {
    /// These cells and what they need, or every cell from a fresh start.
    Run(Option<Vec<usize>>, Sender<Event>),
    Slide(String, f64, Sender<Event>),
    /// A line from the terminal.
    Aside(String, Sender<(Vec<Output>, Option<String>)>),
    Complete(String, String, Sender<Vec<String>>),
}

pub enum Event {
    Plan(Vec<usize>),
    /// This cell has settled.
    Cell(usize),
    Done(Result<Vec<usize>, String>),
}

pub struct Shared {
    book: Mutex<Book>,
    jobs: Mutex<Sender<Job>>,
    stop: AtomicBool,
}

impl Shared {
    pub fn new(book: Book) -> (Arc<Shared>, Receiver<Job>) {
        let (jobs, queue) = channel();
        (Arc::new(Shared { book: Mutex::new(book), jobs: Mutex::new(jobs), stop: AtomicBool::new(false) }), queue)
    }

    /// A thread that failed while it held the book left whole cells in it.
    pub fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).send(job);
    }

    /// Stops the run in hand and keeps what it has done.
    pub fn stop(&self) {
        if !self.book().running.is_empty() {
            self.stop.store(true, Ordering::Relaxed);
            engine::interrupt();
        }
    }
}

pub struct Runner {
    shared: Arc<Shared>,
    engine: Engine,
    /// The project's files as this engine read them.
    files: BTreeMap<String, String>,
    /// How many times a cell that reaches the world has run.
    runs: usize,
}

const TEXT: &str = "a slider's value is a finite number";

impl Runner {
    pub fn new(shared: Arc<Shared>) -> Runner {
        let path = shared.book().path.clone();
        Runner { shared, engine: Engine::file(&path), files: BTreeMap::new(), runs: 0 }
    }

    /// Takes jobs until an interrupt comes with none in hand, or `on` says
    /// to stop.
    pub fn serve(&mut self, jobs: &Receiver<Job>, on: impl Fn() -> bool) {
        while on() {
            match jobs.recv_timeout(Duration::from_millis(100)) {
                Ok(job) => self.job(job),
                Err(RecvTimeoutError::Timeout) if interrupt::take() => return,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    pub fn job(&mut self, job: Job) {
        match job {
            Job::Run(cells, events) => {
                let ran = self.run(cells, &events);
                let _ = events.send(Event::Done(ran));
            }
            Job::Slide(name, to, events) => {
                let ran = self.slide(&name, to, &events);
                let _ = events.send(Event::Done(ran));
            }
            Job::Aside(source, reply) => {
                let _ = reply.send(self.aside(&source));
            }
            Job::Complete(word, line, reply) => {
                let _ = reply.send(crate::repl::candidates(&word, &line, &self.engine));
            }
        }
    }

    fn fresh(&mut self) {
        let mut book = self.shared.book();
        self.engine = Engine::file(&book.path);
        self.files = book.analysis.files.clone();
        book.live.clear();
    }

    /// Runs the whole notebook now, on this thread.
    pub fn all(&mut self) -> Result<Vec<usize>, String> {
        let (events, _kept) = channel();
        self.run(None, &events)
    }

    fn run(&mut self, cells: Option<Vec<usize>>, events: &Sender<Event>) -> Result<Vec<usize>, String> {
        {
            let mut book = self.shared.book();
            // A file the notebook uses may have changed since.
            let source = book.document.source.clone();
            book.adopt(source);
            if !book.analysis.problems.is_empty() {
                return Err(book.problems().join("\n"));
            }
            if cells.iter().flatten().any(|c| *c >= book.document.cells.len()) {
                return Err("unknown cell".into());
            }
        }
        if cells.is_none() || self.shared.book().analysis.files != self.files {
            self.fresh();
        }
        let code = |i: &usize| self.shared.book().document.cells[*i].kind == CellKind::Code;
        let all = 0..self.shared.book().document.cells.len();
        let asked: BTreeSet<usize> = cells.map_or(all.collect(), BTreeSet::from_iter).into_iter().filter(code).collect();
        let plan = {
            let book = self.shared.book();
            let behind = book.analysis.closure(asked.iter().copied());
            behind.into_iter().filter(|i| asked.contains(i) || book.alive(*i).is_none()).collect()
        };
        self.go(plan, events)
    }

    fn slide(&mut self, name: &str, to: f64, events: &Sender<Event>) -> Result<Vec<usize>, String> {
        if !to.is_finite() {
            return Err(TEXT.into());
        }
        let plan = {
            let mut book = self.shared.book();
            let unknown = || format!("unknown input '{name}'; run its cell first");
            let owner = book.analysis.owner(name).filter(|o| book.analysis.cells[*o].sliders.iter().any(|s| s == name));
            let owner = owner.ok_or_else(unknown)?;
            book.alive(owner).ok_or_else(unknown)?;
            let analysis = book.analysis.clone();
            // Another cell reaching the world waits for somebody to ask.
            let before: BTreeSet<usize> = (0..analysis.cells.len()).filter(|i| book.alive(*i).is_some()).collect();
            book.moved.insert(name.to_string(), to);
            let mut plan = BTreeSet::from([owner]);
            for cell in analysis.dependents(owner) {
                let behind = analysis.closure([cell]);
                let moves = |i: &usize| *i == owner || analysis.dependents(owner).contains(i);
                let fine = |i: &usize| !analysis.cells[*i].effectful || *i == owner || !moves(i) && before.contains(i);
                if behind.iter().all(fine) {
                    plan.extend(behind.into_iter().filter(|i| moves(i) || !before.contains(i)));
                }
            }
            plan
        };
        self.go(plan, events)
    }

    /// Runs cells in the order they are written.
    fn go(&mut self, plan: BTreeSet<usize>, events: &Sender<Event>) -> Result<Vec<usize>, String> {
        self.shared.stop.store(false, Ordering::Relaxed);
        interrupt::take();
        self.engine.settle();
        let (document, analysis) = {
            let mut book = self.shared.book();
            let ids: Vec<&String> = book.analysis.cells.iter().filter_map(|c| c.identity.as_ref()).collect();
            let gone: Vec<String> = book.live.keys().filter(|id| !ids.contains(id)).cloned().collect();
            for id in gone {
                if let Some(live) = book.live.remove(&id) {
                    self.engine.forget(&live.names);
                }
            }
            let ids = plan.iter().filter_map(|i| book.analysis.cells[*i].identity.clone()).collect();
            book.running = ids;
            (book.document.clone(), book.analysis.clone())
        };
        let _ = events.send(Event::Plan(plan.iter().copied().collect()));
        let mut ran = Vec::new();
        for cell in plan {
            let facts = &analysis.cells[cell];
            let stopped = self.shared.stop.load(Ordering::Relaxed) || interrupt::take();
            if stopped {
                self.shared.stop.store(true, Ordering::Relaxed);
            }
            let input = {
                let mut book = self.shared.book();
                if stopped {
                    book.running.clear();
                }
                book.input(cell).filter(|_| !stopped && facts.error.is_none())
            };
            if let Some(input) = input {
                let moved = self.shared.book().moved.clone();
                if let Some(old) = self.shared.book().live.remove(facts.identity.as_deref().unwrap_or_default()) {
                    self.engine.forget(&old.names);
                }
                let began = Instant::now();
                let source = &document.cells[cell].source;
                let out = self.engine.cell(source, facts.seed(), &moved);
                let seconds = began.elapsed().as_secs_f64();
                if matches!(out.result, Err(Stop::Interrupted)) {
                    interrupt::take();
                    self.shared.stop.store(true, Ordering::Relaxed);
                }
                let mut key = input.clone();
                if facts.effectful || facts.declares {
                    self.runs += 1;
                    key += &format!("#{}", self.runs);
                }
                let mut book = self.shared.book();
                let operations = out.operations.clone();
                let (outputs, error) = settled(source, out);
                let id = facts.identity.clone().unwrap_or_default();
                if error.is_none() {
                    let names = facts.definitions.iter().cloned().collect();
                    book.live.insert(id.clone(), Live { input, key: key.clone(), names });
                } else {
                    key = input;
                }
                let outcome = Outcome { key, outputs, error, operations, seconds };
                // The reader may have moved or edited cells meanwhile.
                for i in 0..book.analysis.cells.len() {
                    if book.analysis.cells[i].identity.as_ref() == Some(&id) {
                        book.results[i] = Some(outcome.clone());
                    }
                }
                ran.push(cell);
            }
            if let Some(id) = &facts.identity {
                self.shared.book().running.remove(id);
            }
            let _ = events.send(Event::Cell(cell));
        }
        self.shared.book().running.clear();
        Ok(ran)
    }

    fn aside(&mut self, source: &str) -> (Vec<Output>, Option<String>) {
        let tree = monty_derive::parse(source).unwrap_or_default();
        let found = read(&tree, &Known::default(), &|_| None);
        let mut wanted: BTreeSet<usize> = BTreeSet::new();
        {
            let book = self.shared.book();
            if !book.analysis.problems.is_empty() {
                return (vec![], Some(book.problems().join("\n")));
            }
            let owners = found.references.iter().chain(&found.definitions).chain(found.changes.keys());
            for cell in book.analysis.closure(owners.filter_map(|n| book.analysis.owner(n))) {
                if book.alive(cell).is_some() {
                    continue;
                }
                if book.analysis.cells[cell].effectful {
                    return (vec![], Some(format!("run cell {} first", book.title(cell))));
                }
                wanted.insert(cell);
            }
        }
        if !wanted.is_empty() {
            let (events, _kept) = channel();
            if let Err(e) = self.go(wanted, &events) {
                return (vec![], Some(e));
            }
        }
        if let Some(name) = self.changes(&tree) {
            return (vec![], Some(format!("'{name}' belongs to a cell, and the terminal cannot change it")));
        }
        settled("", self.engine.aside(source))
    }

    /// A cell's name that running this would change.
    fn changes(&mut self, tree: &[monty_syntax::ast::Stmt]) -> Option<String> {
        let types = self.engine.types_in(tree);
        let found = read(tree, &Known::default(), &types);
        let book = self.shared.book();
        found.changes.into_keys().find(|n| book.analysis.owner(n).is_some())
    }
}

/// What a page shows of a run. A slider the cell made comes before its value,
/// and stands in for it when the value is the slider.
fn settled(source: &str, ran: Ran) -> (Vec<Output>, Option<String>) {
    let mut out = Vec::new();
    if !ran.printed.is_empty() {
        out.push(Output::Printed(ran.printed.trim_end_matches('\n').to_string()));
    }
    let tree = monty_syntax::parse(source).unwrap_or_default();
    let last = tree.last().and_then(|s| match &s.kind {
        StmtKind::Expr(e) => match &e.kind {
            ExprKind::Name(n) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    });
    let shown = last.is_some_and(|n| ran.sliders.iter().any(|s| s.binding == n));
    for s in ran.sliders {
        out.push(Output::Value(Shown { text: monty_vm::text::number(s.value), rich: Some(Rich::Slider(s)) }));
    }
    match ran.result {
        Ok(value) => {
            out.extend(value.filter(|_| !shown).map(Output::Value));
            (out, None)
        }
        Err(Stop::Error(message)) => (out, Some(message)),
        Err(Stop::Interrupted) => (out, Some("interrupted".into())),
    }
}

/// A runner over a file, for a command that needs no server.
pub fn open(path: &Path) -> Result<(Arc<Shared>, Runner), String> {
    let (shared, _) = Shared::new(Book::open(path)?);
    let runner = Runner::new(shared.clone());
    Ok((shared, runner))
}

#[cfg(test)]
mod tests {
    use super::super::book::Status;
    use super::super::document::{Change, Edits};
    use super::*;

    struct Open {
        shared: Arc<Shared>,
        runner: Runner,
        dir: std::path::PathBuf,
    }

    impl Drop for Open {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Open {
        fn new(name: &str, source: &str) -> Open {
            let dir = std::env::temp_dir().join(format!("monty-notebook-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("n.mt"), source).unwrap();
            let (shared, runner) = open(&dir.join("n.mt")).unwrap();
            Open { shared, runner, dir }
        }

        fn run(&mut self, cells: &[usize]) -> Vec<usize> {
            let (events, _kept) = channel();
            self.runner.run(Some(cells.to_vec()), &events).unwrap()
        }

        fn slide(&mut self, name: &str, to: f64) -> Result<Vec<usize>, String> {
            let (events, _kept) = channel();
            self.runner.slide(name, to, &events)
        }

        fn edit(&self, cell: usize, text: &str) {
            let mut book = self.shared.book();
            let saved = book.saved.clone();
            book.draft(&Edits::from([(cell, text.to_string())]), &saved).unwrap();
        }

        fn states(&self) -> Vec<&'static str> {
            let book = self.shared.book();
            (0..book.document.cells.len()).map(|i| book.status(i).word()).collect()
        }

        fn text(&self, cell: usize) -> String {
            let book = self.shared.book();
            let result = book.results[cell].as_ref().unwrap();
            let text = |o: &Output| match o {
                Output::Printed(t) => format!("> {t}"),
                Output::Value(s) => s.text.clone(),
            };
            result.outputs.iter().map(text).chain(book.error(cell)).collect::<Vec<_>>().join("\n")
        }
    }

    #[test]
    fn a_run_does_only_what_is_missing() {
        let mut n = Open::new("missing", "# %%\nlet x = 1\n# %%\nlet y = x + 1\ny\n# %%\nx * 10\n");
        assert_eq!(n.states(), ["stale"; 3]);
        assert_eq!(n.run(&[1]), [0, 1]);
        assert_eq!((n.text(1), n.states()), ("2".into(), vec!["ready", "ready", "stale"]));
        assert_eq!(n.run(&[2]), [2]);
        n.edit(0, "let x = 5");
        assert_eq!(n.states(), ["stale"; 3]);
        assert_eq!(n.text(1), "2");
        assert_eq!(n.run(&[1]), [0, 1]);
        assert_eq!((n.text(1), n.states()), ("6".into(), vec!["ready", "ready", "stale"]));
        n.edit(2, "x * 100");
        assert_eq!(n.states(), ["ready", "ready", "stale"]);
    }

    #[test]
    fn an_edit_undone_is_current_again() {
        let mut n = Open::new("undone", "# %%\nlet x = 1\n# %%\nx\n");
        n.runner.all().unwrap();
        n.edit(0, "let x = 2");
        assert_eq!(n.states(), ["stale", "stale"]);
        n.edit(0, "let x = 1  # the same");
        assert_eq!(n.states(), ["ready", "ready"]);
    }

    #[test]
    fn an_error_holds_back_only_what_needs_it() {
        let mut n = Open::new("held", "# %% bad\nlet xs = [1]\nlet x = xs[4]\n# %%\nx + 1\n# %%\n2\n");
        n.runner.all().unwrap();
        assert_eq!(n.states(), ["error", "blocked", "ready"]);
        let book = n.shared.book();
        assert_eq!(book.error(1).unwrap(), "blocked by the error in cell 'bad'");
    }

    #[test]
    fn a_name_goes_with_its_cell() {
        let mut n = Open::new("gone", "# %%\nlet x = 1\n# %%\nx\n");
        n.runner.all().unwrap();
        let saved = n.shared.book().saved.clone();
        n.shared.book().restructure(&Edits::new(), Change::Delete(0), &saved).unwrap();
        assert_eq!(n.states(), ["error"]);
        n.run(&[0]);
        assert!(n.runner.aside("x").1.unwrap().contains("unknown name 'x'"));
    }

    #[test]
    fn samples_do_not_depend_on_what_ran_first() {
        let source = "# %%\nlet a = gauss(0, 1)\n# %%\nlet b = gauss(0, 1)\n# %%\nmean(b)\n# %%\nmean(a)\n";
        let mut first = Open::new("order1", source);
        first.runner.all().unwrap();
        let mut second = Open::new("order2", source);
        second.run(&[3]);
        second.run(&[2]);
        assert_eq!((first.text(2), first.text(3)), (second.text(2), second.text(3)));
        assert_ne!(first.text(2), first.text(3));
        second.edit(0, "let a = gauss(5, 1)");
        second.run(&[2, 3]);
        assert_eq!(first.text(2), second.text(2));
    }

    #[test]
    fn a_slider_moves_what_reads_it() {
        let source = "# %%\nlet k = slider(0, 10, value: 2, label: \"K\")\nk\n# %%\nlet y = k * 2\ny\n# %%\nlet t = Clock.now()\nk + t\n# %%\n1\n";
        let mut n = Open::new("slider", source);
        assert_eq!(n.slide("k", 3.0).unwrap_err(), "unknown input 'k'; run its cell first");
        n.runner.all().unwrap();
        assert_eq!(n.slide("k", 5.0).unwrap(), [0, 1]);
        assert_eq!((n.text(0), n.text(1)), ("5".into(), "10".into()));
        assert_eq!(n.states(), ["ready", "ready", "stale", "ready"]);
        n.slide("k", 50.0).unwrap();
        assert_eq!(n.text(1), "20");
        assert!(n.slide("y", 1.0).is_err() && n.slide("k", f64::NAN).is_err());
    }

    #[test]
    fn a_type_made_again_is_the_one_its_readers_know() {
        let source = "# %%\ntype Tree = {n: num, kids: Tree[]}\n# %%\nlet t: Tree = {n: 1, kids: []}\n# %%\nfn count(t: Tree) -> num => 1 + len(t.kids)\ncount(t)\n";
        let mut n = Open::new("types", source);
        n.runner.all().unwrap();
        n.run(&[0]);
        assert_eq!(n.states(), ["ready", "stale", "stale"]);
        assert_eq!(n.run(&[2]), [1, 2]);
        assert_eq!(n.text(2), "1");
    }

    #[test]
    fn the_terminal_leaves_no_trace() {
        let mut n = Open::new("aside", "# %%\nlet xs = [1, 2]\n# %%\nlet t = Clock.now()\n");
        assert!(n.runner.aside("t").1.unwrap().contains("run cell 1 first"));
        let (out, error) = n.runner.aside("let y = xs.sum()\nmath.sqrt(y + 1)");
        assert_eq!(error, None);
        assert!(matches!(&out[..], [Output::Value(s)] if s.text == "2"));
        assert!(n.runner.aside("y").1.is_some());
        assert!(n.runner.aside("xs.push(3)").1.unwrap().contains("'xs' belongs to a cell"));
        assert!(n.runner.aside("let xs = 3\nxs").1.is_none());
        assert_eq!(n.runner.aside("xs").0.len(), 1);
        assert_eq!(n.shared.book().status(0), Status::Ready);
    }

    #[test]
    fn a_file_the_notebook_uses_is_read_again_once_it_changes() {
        let mut n = Open::new("module", "# %%\nuse \"./lib.mt\"\nlib.k\n");
        std::fs::write(n.dir.join("lib.mt"), "let k = 1\n").unwrap();
        n.run(&[0]);
        assert_eq!(n.text(0), "1");
        std::fs::write(n.dir.join("lib.mt"), "let k = 2\n").unwrap();
        n.run(&[0]);
        assert_eq!(n.text(0), "2");
    }
}
