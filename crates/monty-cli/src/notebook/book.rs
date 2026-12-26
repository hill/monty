//! An open notebook: its text, what each cell last showed, and whether that
//! is still what the cell would show.

use super::analysis::{analyse, Analysis, Facts};
use super::document::{conflicted, revision, Change, Document, Edits};
use crate::facts::loader;
use crate::fmt::replace;
use crate::out::reason;
use crate::project;
use monty_syntax::cells::CellKind;
use monty_vm::{Event, Shown};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub enum Output {
    Printed(String),
    Value(Shown),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Ready,
    Stale,
    Running,
    Error,
    Blocked,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Ready => "ready",
            Status::Stale => "stale",
            Status::Running => "running",
            Status::Error => "error",
            Status::Blocked => "blocked",
        }
    }
}

/// What a cell did when it last ran.
#[derive(Clone, Default)]
pub struct Result {
    /// What it ran on. See `Book::input`.
    pub key: String,
    pub outputs: Vec<Output>,
    pub error: Option<String>,
    /// The models it asked.
    pub operations: Vec<Event>,
    pub seconds: f64,
}

/// A cell whose names the engine holds.
#[derive(Clone)]
pub struct Live {
    pub input: String,
    /// Stands for its values, to the cells that read them.
    pub key: String,
    pub names: Vec<String>,
}

pub struct Book {
    pub path: PathBuf,
    pub document: Arc<Document>,
    pub analysis: Arc<Analysis>,
    pub results: Vec<Option<Result>>,
    /// By identity.
    pub live: HashMap<String, Live>,
    /// Sliders a reader has moved.
    pub moved: BTreeMap<String, f64>,
    /// What the file held when it was last read or written. Edits nobody has
    /// saved leave this where it is, so a save can tell a change from outside.
    pub saved: String,
    /// The cells being run, by identity.
    pub running: BTreeSet<String>,
}

const CHANGED: &str = "the notebook changed on disk; reload before";

impl Book {
    pub fn open(path: &Path) -> std::result::Result<Book, String> {
        let source = project::read(path)?;
        let path = path.canonicalize().map_err(|e| reason(&e))?;
        let mut book = Book {
            path,
            document: Arc::new(Document::new(String::new())),
            analysis: Arc::default(),
            results: vec![],
            live: HashMap::new(),
            moved: BTreeMap::new(),
            saved: revision(&source),
            running: BTreeSet::new(),
        };
        book.adopt(source);
        Ok(book)
    }

    /// Takes a new source. A cell that still computes the same keeps what it
    /// showed, and one that was edited keeps it as stale.
    pub fn adopt(&mut self, source: String) {
        let document = Document::new(source);
        let analysis = analyse(&document, Some(&self.path), loader());
        let ids: Vec<Option<String>> = self.analysis.cells.iter().map(|c| c.identity.clone()).collect();
        let mut old = std::mem::take(&mut self.results);
        old.resize(ids.len(), None);
        let mut results: Vec<Option<Result>> = analysis
            .cells
            .iter()
            .map(|c| c.identity.as_ref().and_then(|id| ids.iter().position(|o| o.as_ref() == Some(id))).and_then(|i| old[i].take()))
            .collect();
        for (index, cell) in document.cells.iter().enumerate() {
            if results[index].is_some() || cell.kind == CellKind::Markdown {
                continue;
            }
            let before = &self.document.cells;
            let named = cell.name.as_ref().and_then(|n| before.iter().position(|c| c.name.as_ref() == Some(n)));
            let same = named.or((before.len() == document.cells.len()).then_some(index));
            results[index] = same.and_then(|i| old.get_mut(i)?.take());
        }
        self.moved.retain(|name, _| analysis.cells.iter().any(|c| c.sliders.contains(name)));
        (self.document, self.analysis, self.results) = (Arc::new(document), Arc::new(analysis), results);
    }

    fn facts(&self, cell: usize) -> &Facts {
        &self.analysis.cells[cell]
    }

    /// Everything a cell's values follow from: what it computes, where its
    /// sliders stand and the values it reads. None while one it reads from has
    /// none.
    pub fn input(&self, cell: usize) -> Option<String> {
        let facts = self.facts(cell);
        let mut out = facts.identity.clone()?;
        for name in &facts.sliders {
            if let Some(v) = self.moved.get(name) {
                out += &format!(" {name}={v}");
            }
        }
        for need in &facts.needs {
            out += " ";
            out += &self.alive(*need)?.key;
        }
        Some(revision(&out))
    }

    /// The cell's values in the engine, if they are what it would give now.
    pub fn alive(&self, cell: usize) -> Option<&Live> {
        let live = self.live.get(self.facts(cell).identity.as_ref()?)?;
        (self.input(cell)? == live.input).then_some(live)
    }

    pub fn status(&self, cell: usize) -> Status {
        let facts = self.facts(cell);
        if self.document.cells[cell].kind == CellKind::Markdown {
            return Status::Ready;
        }
        if facts.identity.as_ref().is_some_and(|id| self.running.contains(id)) {
            return Status::Running;
        }
        if facts.error.is_some() {
            return Status::Error;
        }
        if self.blocker(cell).is_some() {
            return Status::Blocked;
        }
        let Some(result) = &self.results[cell] else { return Status::Stale };
        let current = match self.alive(cell) {
            Some(live) => live.key == result.key,
            None => result.error.is_some() && self.input(cell).as_ref() == Some(&result.key),
        };
        match (current, &result.error) {
            (false, _) => Status::Stale,
            (true, Some(_)) => Status::Error,
            (true, None) => Status::Ready,
        }
    }

    /// The nearest failed cell a cell waits on.
    pub fn blocker(&self, cell: usize) -> Option<usize> {
        self.facts(cell).needs.iter().find_map(|n| match self.status(*n) {
            Status::Error => Some(*n),
            Status::Blocked => self.blocker(*n),
            _ => None,
        })
    }

    /// What to call a cell when speaking of it.
    pub fn title(&self, cell: usize) -> String {
        match &self.document.cells[cell].name {
            Some(name) => format!("'{name}'"),
            None => cell.to_string(),
        }
    }

    pub fn error(&self, cell: usize) -> Option<String> {
        if let Some(e) = &self.facts(cell).error {
            return Some(e.clone());
        }
        match self.status(cell) {
            Status::Error => self.results[cell].as_ref()?.error.clone(),
            Status::Blocked => {
                Some(format!("blocked by the error in cell {}", self.title(self.blocker(cell)?)))
            }
            _ => None,
        }
    }

    pub fn problems(&self) -> Vec<String> {
        self.analysis.problems.iter().map(|p| format!("{} (line {})", p.message, p.line)).collect()
    }

    /// Whether the file no longer holds what was last read from it.
    pub fn moved_on(&self) -> bool {
        project::read(&self.path).map_or(true, |s| revision(&s) != self.saved)
    }

    pub fn reload(&mut self) -> std::result::Result<(), String> {
        let source = project::read(&self.path)?;
        self.saved = revision(&source);
        self.adopt(source);
        Ok(())
    }

    /// Takes an editor's unsaved text for the cells it changed. Running is not
    /// saving, so the file stays as it is.
    pub fn draft(&mut self, edits: &Edits, against: &str) -> std::result::Result<(), String> {
        if against != self.saved {
            return Err(format!("{CHANGED} running"));
        }
        let source = self.document.edited(edits)?;
        self.adopt(source);
        Ok(())
    }

    pub fn save(&mut self, edits: &Edits, against: &str) -> std::result::Result<(), String> {
        let source = self.document.edited(edits)?;
        self.write(source, against)
    }

    /// A change to the cells, and with it the edits not yet saved. Gives the
    /// place of a cell it added.
    pub fn restructure(&mut self, edits: &Edits, change: Change, against: &str) -> std::result::Result<Option<usize>, String> {
        let (source, added) = Document::new(self.document.edited(edits)?).changed(change)?;
        self.write(source, against)?;
        Ok(added)
    }

    fn write(&mut self, source: String, against: &str) -> std::result::Result<(), String> {
        let held = project::read(&self.path)?;
        if against != self.saved || revision(&held) != self.saved {
            return Err(format!("{CHANGED} saving"));
        }
        if conflicted(&held) {
            return Err("resolve Git conflict markers before saving".into());
        }
        if source != held {
            replace(&self.path, &source).map_err(|e| format!("cannot write {}: {}", self.path.display(), reason(&e)))?;
        }
        self.saved = revision(&source);
        self.adopt(source);
        Ok(())
    }
}
