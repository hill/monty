//! Questions about a program that a tool asks and nothing runs to answer.
//! `docs/mentat.md` is the protocol.

mod definitions;
pub mod lines;
mod search;
mod shape;
mod types;

use crate::facts;
use crate::lint::{Finding, Severity};
use crate::lsp::analysis::{self, Analysis};
use crate::lsp::text::Program;
use crate::mcp::follow_owner;
use monty_check::nearest::nearest;
use crate::out::{complain, reason, say, BROKEN_PIPE};
use crate::project;
use definitions::{diff, reaching, source_hash, Definition, Definitions, Diff, File, Library, Owner, Ref};
use lines::Line;
use monty_check::{HoleFact, Loader, Target};
use monty_syntax::ast::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{ErrorKind, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

pub const PROTOCOL: &str = "monty-mentat/2";

/// Each query, what it is for, and the fields it reads.
const QUERIES: &[(&str, &str, &[&str])] = &[
    ("describe", "Describe this protocol and its query families.", &[]),
    ("holes", "List typed holes and their stable addresses.", FILE),
    ("type-at", "Return the required type at one typed hole.", HOLE),
    ("fits", "Rank expressions which satisfy one typed hole.", HOLE),
    ("path", "Find short call compositions which satisfy one typed hole.", &["path", "source", "fill", "at", "depth", "budget"]),
    ("surface", "List public definitions and checked types.", &["path", "source", "fill", "package", "budget"]),
    ("hash", "Return one definition's source, structure, interface and closure hashes.", &["path", "source", "fill", "of", "budget"]),
    ("dependents", "Return definitions which depend on one definition.", &["path", "source", "fill", "of", "transitive", "budget"]),
    ("changed-since", "Compare two source snapshots by checked definition.", &["before", "after", "budget"]),
    ("impact", "Check an unsaved source replacement and report new failures.", FILE),
    ("check", "Return every mistake and hole, and the text once its holes are filled.", FILE),
];

const FILE: &[&str] = &["path", "source", "fill", "budget"];
const HOLE: &[&str] = &["path", "source", "fill", "at", "budget"];

/// The longest request line, in bytes.
pub const LONGEST_REQUEST: usize = 4 << 20;
/// The longest source file, in bytes.
const LONGEST_SOURCE: usize = 1 << 20;
/// The most files a question about the whole project looks through.
const MOST_FILES: usize = 2000;
/// How many files stay analysed.
const KEPT: usize = 128;
const LEAST_BUDGET: u64 = 64;
const DEEPEST_PATH: u64 = 6;

pub struct Refusal {
    code: &'static str,
    message: String,
    details: Option<Value>,
}

impl Refusal {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Refusal { code, message: message.into(), details: None }
    }

    fn with(self, details: Value) -> Self {
        Refusal { details: Some(details), ..self }
    }

    fn json(self) -> Value {
        let mut error = json!({"code": self.code, "message": self.message});
        if let Some(details) = self.details {
            error["details"] = details;
        }
        json!({"protocol": PROTOCOL, "ok": false, "complete": true, "error": error})
    }
}

type Answer = Result<Map<String, Value>, Refusal>;

struct Hole {
    address: String,
    definition: Option<String>,
    test: Option<String>,
    fact: HoleFact,
}

/// One file, analysed.
pub struct Read {
    analysis: Analysis,
    definitions: Definitions,
    holes: Vec<Hole>,
    hash: String,
    /// As a request would name it.
    shown: String,
}

impl Read {
    fn new(analysis: Analysis, library: &Library, shown: String) -> Read {
        let names = analysis::names(&analysis.checked);
        let source = &analysis.program.source;
        let file = File { source, tree: &analysis.tree, checked: &analysis.checked, names: &names };
        let definitions = file.definitions(library);
        let mut addresses = HashMap::new();
        let mut taken: HashMap<String, usize> = HashMap::new();
        for s in analysis.tree.iter().filter(|s| !matches!(s.kind, StmtKind::Module { .. })) {
            let root = root(s);
            let count = taken.entry(root.clone()).or_default();
            *count += 1;
            let root = if *count > 1 { format!("{root}#{count}") } else { root };
            shape::addresses(&shape::stmt(s), &root, &mut addresses);
        }
        let holes = analysis.checked.holes.iter().map(|fact| {
            let (line, col) = (fact.pos.line, fact.pos.col);
            let (definition, test) = match definitions.owner(line) {
                Some(Owner::Definition(i)) => (Some(definitions.all[i].name.clone()), None),
                Some(Owner::Loose(i)) => (None, definitions.loose[i].test.clone()),
                None => (None, None),
            };
            let address = addresses.get(&fact.id).cloned().unwrap_or_else(|| format!("hole-{line}-{col}"));
            Hole { address, definition, test, fact: fact.clone() }
        });
        let holes = holes.collect();
        let hash = source_hash(source);
        Read { definitions, holes, hash, shown, analysis }
    }

    fn source(&self) -> Value {
        json!({"path": self.shown, "hash": self.hash})
    }

    fn hole(&self, at: Option<&str>) -> Result<&Hole, Refusal> {
        let known = || json!({"holes": self.holes.iter().map(|h| &h.address).collect::<Vec<_>>()});
        let Some(at) = at else {
            return match self.holes.as_slice() {
                [one] => Ok(one),
                [] => Err(Refusal::new("unknown-hole", "there is no hole in this file").with(known())),
                many => {
                    let message = format!("this file has {} holes, so name one with 'at'", many.len());
                    Err(Refusal::new("unknown-hole", message).with(known()))
                }
            };
        };
        if let Some(exact) = self.holes.iter().find(|h| h.address == at) {
            return Ok(exact);
        }
        let below = format!("{at}/");
        let found: Vec<&Hole> = self.holes.iter().filter(|h| h.address.starts_with(&below)).collect();
        match found.as_slice() {
            [one] => Ok(one),
            many => {
                let message = format!("expected one hole at '{at}', found {}", many.len());
                Err(Refusal::new("unknown-hole", message).with(known()))
            }
        }
    }

    fn definition(&self, name: &str) -> Result<&Definition, Refusal> {
        self.definitions.get(name).ok_or_else(|| {
            let refusal = Refusal::new("unknown-definition", format!("unknown definition '{name}'"));
            match nearest(name, self.definitions.all.iter().map(|d| d.name.as_str())) {
                Some(close) => refusal.with(json!({"nearest": close})),
                None => refusal,
            }
        })
    }

    /// The definition a line belongs to, or the test.
    fn place(&self, line: u32) -> Value {
        match self.definitions.owner(line) {
            Some(Owner::Definition(i)) => json!({"definition": self.definitions.all[i].name}),
            Some(Owner::Loose(i)) => json!({"definition": null, "test": self.definitions.loose[i].test}),
            None => json!({"definition": null}),
        }
    }

    fn finding(&self, f: &Finding) -> Value {
        let mut out = json!({"line": f.line, "col": f.col, "end": f.end, "message": f.message, "hint": f.hint, "path": self.shown});
        let place = self.place(f.line);
        out["definition"] = place["definition"].clone();
        if place["test"].is_string() {
            out["test"] = place["test"].clone();
        }
        out
    }

    fn mistakes(&self) -> impl Iterator<Item = &Finding> {
        self.analysis.findings.iter().filter(|f| f.severity == Severity::Error)
    }
}

/// What the addresses inside a statement start with.
fn root(s: &Stmt) -> String {
    match &s.kind {
        StmtKind::Let { name, .. } | StmtKind::Type { name, .. } | StmtKind::Test { name, .. } => name.clone(),
        StmtKind::LetPair { first, .. } => first.clone(),
        StmtKind::Fn(f) => f.sig.name.clone(),
        StmtKind::Service(d) => d.name.clone(),
        StmtKind::Layer(d) => d.name.clone(),
        _ => format!("statement-{}", s.pos.line),
    }
}

/// A field that has to be text if it is there at all.
fn text<'a>(request: &'a Map<String, Value>, field: &str) -> Result<Option<&'a str>, Refusal> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) if field == "source" => Err(Refusal::new("bad-source", "source must be a string")),
        Some(_) => Err(Refusal::new("bad-request", format!("{field} must be a string"))),
    }
}

const MAIN_FILE: &str = "main.mt";

/// A static analysis service for one project. It stays warm, so a second
/// question about the same text costs little.
pub struct Mentat {
    root: PathBuf,
    library: Rc<Library>,
    /// The newest last.
    kept: VecDeque<(PathBuf, String, Rc<Read>)>,
}

/// The source a request is about, the address of its hole, and the start of the
/// answer.
type Asked = (Rc<Read>, String, Map<String, Value>);

impl Mentat {
    pub fn new(root: &Path) -> Result<Mentat, String> {
        let real = root.canonicalize().map_err(|e| format!("cannot open {}: {}", root.display(), reason(&e)))?;
        if !real.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
        let library = Rc::new(Library::new(facts::loader_within(&real)));
        Ok(Mentat { root: real, library, kept: VecDeque::new() })
    }

    /// Answers one request, whatever it holds.
    pub fn ask(&mut self, request: &Value) -> Value {
        match catch_unwind(AssertUnwindSafe(|| self.reply(request))) {
            Ok(Ok(answer)) => answer,
            Ok(Err(refusal)) => refusal.json(),
            Err(_) => {
                // What it was in the middle of may be half done.
                self.forget();
                Refusal::new("internal-error", "monty itself failed on this request").json()
            }
        }
    }

    fn forget(&mut self) {
        self.library = Rc::new(Library::new(facts::loader_within(&self.root)));
        self.kept.clear();
    }

    fn reply(&mut self, request: &Value) -> Result<Value, Refusal> {
        let request = request.as_object().ok_or_else(|| Refusal::new("bad-request", "a request is a JSON object"))?;
        let names = || QUERIES.iter().map(|(n, ..)| *n);
        let query = text(request, "ask")?.unwrap_or_default();
        let Some((_, _, fields)) = QUERIES.iter().find(|(n, ..)| *n == query) else {
            let message = match query {
                "" => "say which query to answer with 'ask'".to_string(),
                _ => format!("unknown Mentat query '{query}'"),
            };
            let mut details = json!({"queries": names().collect::<Vec<_>>()});
            if let Some(close) = nearest(query, names()) {
                details["nearest"] = close.into();
            }
            return Err(Refusal::new("unknown-query", message).with(details));
        };
        if let Some(field) = request.keys().find(|k| *k != "ask" && *k != "budget" && !fields.contains(&k.as_str())) {
            let refusal = Refusal::new("bad-request", format!("{query} takes no field '{field}'"));
            return Err(refusal.with(json!({"fields": fields})));
        }
        let budget = match request.get("budget") {
            None | Some(Value::Null) => None,
            Some(b) => Some(b.as_u64().filter(|b| *b >= LEAST_BUDGET).ok_or_else(|| {
                Refusal::new("bad-budget", format!("budget must be a whole number of at least {LEAST_BUDGET} bytes"))
            })?),
        };
        self.refresh();
        let answer = match query {
            "describe" => describe(),
            "holes" => self.holes(request),
            "type-at" => self.type_at(request),
            "fits" => self.fits(request),
            "path" => self.path(request),
            "surface" => self.surface(request),
            "hash" => self.hash(request),
            "dependents" => self.dependents(request),
            "changed-since" => self.changed_since(request),
            "impact" => self.impact(request),
            _ => self.check(request),
        }?;
        let mut out = Map::new();
        out.insert("protocol".into(), PROTOCOL.into());
        out.insert("ok".into(), true.into());
        out.insert("ask".into(), query.into());
        out.insert("complete".into(), true.into());
        out.extend(answer);
        Ok(match budget {
            Some(most) => trimmed(out, most as usize),
            None => Value::Object(out),
        })
    }

    // ── reading ────────────────────────────────────────────────────────

    /// Drops everything known once a module it rests on has changed on disk.
    fn refresh(&mut self) {
        let loader = &self.library.loader;
        let stale = |m: &Rc<monty_check::Module>| {
            matches!(m.target, Target::Path(_)) && !loader.source(&m.target).is_ok_and(|s| s == m.source)
        };
        if loader.modules().iter().any(stale) {
            self.forget();
        }
    }

    /// Where a path leads, once every link on the way has been followed.
    fn locate(&self, relative: &str) -> Result<PathBuf, Refusal> {
        let outside = || Refusal::new("outside-root", format!("path '{relative}' leaves the project root"));
        let mut path = self.root.clone();
        for part in Path::new(relative).components() {
            match part {
                Component::Normal(name) => path.push(name),
                Component::ParentDir => drop(path.pop()),
                Component::CurDir => {}
                Component::RootDir | Component::Prefix(_) => path = PathBuf::from(part.as_os_str()),
            }
            // A link has to be followed before the `..` that comes after it.
            if let Ok(real) = path.canonicalize() {
                path = real;
            }
        }
        if path.starts_with(&self.root) { Ok(path) } else { Err(outside()) }
    }

    fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).to_string_lossy().into_owned()
    }

    fn on_disk(&self, path: &Path, relative: &str) -> Result<String, Refusal> {
        let fails = |why: &str| Refusal::new("source-read", format!("cannot read '{relative}': {why}"));
        let about = std::fs::metadata(path).map_err(|e| match e.kind() {
            ErrorKind::NotFound => fails("no such file"),
            _ => fails(&reason(&e)),
        })?;
        if !about.is_file() {
            return Err(fails("it is not a file"));
        }
        if about.len() > LONGEST_SOURCE as u64 {
            return Err(too_long(relative));
        }
        project::read(path).map_err(|why| fails(&why))
    }

    /// The file a request names, with the text it gives in place of the
    /// file's own, and any hole it fills.
    fn read(&mut self, request: &Map<String, Value>) -> Result<Rc<Read>, Refusal> {
        let relative = text(request, "path")?.unwrap_or(MAIN_FILE);
        let given = text(request, "source")?;
        let path = self.locate(relative)?;
        let source = match given {
            Some(source) => source.to_string(),
            None => self.on_disk(&path, relative)?,
        };
        let read = self.analysed(&path, source, relative)?;
        match request.get("fill") {
            None | Some(Value::Null) => Ok(read),
            Some(Value::Object(fill)) => {
                let source = fill_holes(&read, fill)?;
                self.analysed(&path, source, relative)
            }
            Some(_) => Err(Refusal::new("bad-request", "fill must be an object of holes and what goes in them")),
        }
    }

    fn analysed(&mut self, path: &Path, source: String, relative: &str) -> Result<Rc<Read>, Refusal> {
        let at = self.kept.iter().position(|(p, s, _)| p == path && *s == source);
        if let Some(entry) = at.and_then(|i| self.kept.remove(i)) {
            if entry.2.shown == relative && resolves_as_before(&entry.2.analysis) {
                let read = entry.2.clone();
                self.kept.push_back(entry);
                return Ok(read);
            }
        }
        let read = Rc::new(analyse(&self.library, path, source.clone(), relative)?);
        if resolves_as_before(&read.analysis) {
            self.kept.push_back((path.to_path_buf(), source, read.clone()));
            if self.kept.len() > KEPT {
                self.kept.pop_front();
            }
        }
        Ok(read)
    }

    /// Every file of the project that parses, and what was left out.
    fn project(&mut self) -> (Vec<(PathBuf, Rc<Read>)>, Gaps) {
        let mut found = Vec::new();
        project::walk(&self.root, &mut found);
        found.sort();
        let mut gaps = Gaps { unread: Vec::new(), too_many: found.len() > MOST_FILES };
        found.truncate(MOST_FILES);
        let mut out = Vec::new();
        for path in found {
            let Ok(real) = path.canonicalize() else { continue };
            if !real.starts_with(&self.root) || out.iter().any(|(p, _)| *p == real) {
                continue;
            }
            let shown = self.shown(&real);
            let read = self.on_disk(&real, &shown).and_then(|source| self.analysed(&real, source, &shown));
            match read {
                Ok(read) => out.push((real, read)),
                Err(why) => gaps.unread.push(json!({"path": shown, "message": why.message})),
            }
        }
        (out, gaps)
    }

    // ── answers ────────────────────────────────────────────────────────

    fn holes(&mut self, request: &Map<String, Value>) -> Answer {
        let read = self.read(request)?;
        let hole = |h: &Hole| {
            let wanted = read.analysis.pretty(&h.fact.required);
            let mut out = json!({
                "address": h.address,
                "definition": h.definition,
                "inferred": wanted,
                "location": {"line": h.fact.pos.line, "col": h.fact.pos.col},
                "required": wanted,
                "type_data": data(&read, &h.fact.required),
            });
            if let Some(test) = &h.test {
                out["test"] = test.as_str().into();
            }
            out
        };
        Ok(object(json!({"holes": read.holes.iter().map(hole).collect::<Vec<_>>(), "source": read.source()})))
    }

    fn asked(&mut self, request: &Map<String, Value>) -> Result<Asked, Refusal> {
        let at = text(request, "at")?;
        let read = self.read(request)?;
        let hole = read.hole(at)?;
        let answer = object(json!({
            "at": hole.address,
            "required": read.analysis.pretty(&hole.fact.required),
            "type_data": data(&read, &hole.fact.required),
            "source": read.source(),
        }));
        let address = hole.address.clone();
        Ok((read, address, answer))
    }

    fn type_at(&mut self, request: &Map<String, Value>) -> Answer {
        let (read, at, mut answer) = self.asked(request)?;
        let hole = read.hole(Some(&at))?;
        // What the file declares has a query of its own.
        let own = |name: &str| read.definitions.get(name).is_none() || hole.definition.as_deref() == Some(name);
        let names = search::scope(&hole.fact);
        let local = names.iter().rev().filter(|(n, _)| own(n) && hole.definition.as_deref() != Some(n));
        let local = local.filter(|(_, t)| !matches!(**t, monty_check::Type::Module(_)));
        let scope: Vec<Value> =
            local.map(|(n, t)| json!({"name": n.as_ref(), "type": read.analysis.pretty(t)})).collect();
        answer.insert("scope".into(), scope.into());
        Ok(answer)
    }

    fn fits(&mut self, request: &Map<String, Value>) -> Answer {
        let (read, at, mut answer) = self.asked(request)?;
        let hole = read.hole(Some(&at))?;
        let (found, complete) = search::candidates(&read, &hole.fact, hole.definition.as_deref());
        answer.insert("candidates".into(), found.iter().map(|c| c.json(&at)).collect::<Vec<_>>().into());
        answer.insert("complete".into(), complete.into());
        Ok(answer)
    }

    fn path(&mut self, request: &Map<String, Value>) -> Answer {
        let depth = match request.get("depth") {
            None | Some(Value::Null) => 3,
            Some(d) => d.as_u64().filter(|d| *d <= DEEPEST_PATH).ok_or_else(|| {
                Refusal::new("bad-depth", format!("depth must be a whole number from 0 to {DEEPEST_PATH}"))
            })?,
        };
        let (read, at, mut answer) = self.asked(request)?;
        let hole = read.hole(Some(&at))?;
        let (found, complete) = search::paths(&read, &hole.fact, &at, hole.definition.as_deref(), depth as usize);
        answer.insert("paths".into(), found.into());
        answer.insert("complete".into(), complete.into());
        Ok(answer)
    }

    fn surface(&mut self, request: &Map<String, Value>) -> Answer {
        if let Some(name) = text(request, "package")? {
            if request.contains_key("path") || request.contains_key("source") {
                return Err(Refusal::new("bad-request", "a surface is of a package or of a file"));
            }
            return self.package(name);
        }
        let read = self.read(request)?;
        let of = |d: &Definition| declared(d, data(&read, &d.ty));
        Ok(object(json!({"definitions": public(&read.definitions).map(of).collect::<Vec<_>>(), "source": read.source()})))
    }

    fn package(&self, name: &str) -> Answer {
        let loader: &Rc<Loader> = &self.library.loader;
        let from = self.root.join(MAIN_FILE);
        let module = loader.load(name, "", Some(&from)).map_err(|e| {
            let refusal = Refusal::new("unknown-package", e.error.message.clone());
            match nearest(name, monty_std::PACKAGES.iter().map(|p| p.name)) {
                Some(close) => refusal.with(json!({"nearest": close})),
                None => refusal,
            }
        })?;
        let found = self.library.module(&module.key);
        let names = analysis::names(&module.checked);
        let named = |t: &monty_check::Ty| names.iter().find(|(known, _)| known == t).map(|(_, n)| n.clone());
        let pretty = |t: &monty_check::Ty| monty_check::algebra::pretty(t, &named);
        let of = |d: &Definition| declared(d, types::data(&d.ty, &pretty));
        let shown: Vec<Value> = found.iter().flat_map(|f| public(f)).map(of).collect();
        Ok(object(json!({"definitions": shown, "source": {"package": name, "hash": source_hash(&module.source)}})))
    }

    fn hash(&mut self, request: &Map<String, Value>) -> Answer {
        let of = wanted(request)?;
        let read = self.read(request)?;
        let found = read.definition(of)?;
        Ok(object(json!({"definition": found.name, "hashes": found.hashes.json(), "source": read.source()})))
    }

    fn dependents(&mut self, request: &Map<String, Value>) -> Answer {
        let of = wanted(request)?;
        let transitive = match request.get("transitive") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(Refusal::new("bad-request", "transitive must be true or false")),
        };
        let asked = self.read(request)?;
        asked.definition(of)?;
        let home = self.locate(&asked.shown)?;
        let (mut files, gaps) = self.project();
        // The request may hold a newer text than the disk does.
        match files.iter_mut().find(|(p, _)| *p == home) {
            Some(file) => file.1 = asked.clone(),
            None => files.push((home.clone(), asked.clone())),
        }
        type Node = (PathBuf, String, bool);
        let mut declares: HashMap<(PathBuf, String), PathBuf> = HashMap::new();
        for (path, read) in &files {
            for d in &read.definitions.all {
                declares.insert((path.clone(), d.name.clone()), path.clone());
                // A folder is a module too, made of the files in it.
                if let Some(folder) = path.parent() {
                    declares.entry((folder.to_path_buf(), d.name.clone())).or_insert_with(|| path.clone());
                }
            }
        }
        let mut reverse: HashMap<Node, Vec<Node>> = HashMap::new();
        for (path, read) in &files {
            let own = read.definitions.all.iter().map(|d| ((path.clone(), d.name.clone(), false), &d.refs));
            let tests = read.definitions.loose.iter().filter_map(|l| Some(((path.clone(), l.test.clone()?, true), &l.refs)));
            for (node, refs) in own.chain(tests) {
                for r in refs {
                    let target = match r {
                        Ref::Own(i) => Some((path.clone(), read.definitions.all[*i].name.clone())),
                        Ref::Import { key: Some(key), name, .. } => {
                            let found = declares.get(&(PathBuf::from(&**key), name.clone()));
                            found.map(|file| (file.clone(), name.clone()))
                        }
                        Ref::Import { .. } => None,
                    };
                    if let Some((file, name)) = target {
                        reverse.entry((file, name, false)).or_default().push(node.clone());
                    }
                }
            }
        }
        let mut found: Vec<Node> =
            reaching(&reverse, &(home.clone(), of.to_string(), false), transitive).into_iter().collect();
        found.sort();
        let shown = |(path, name, _): &Node| {
            if *path == home { name.clone() } else { format!("{}::{name}", self.shown(path)) }
        };
        let (tests, uses): (Vec<Node>, Vec<Node>) = found.into_iter().partition(|(_, _, test)| *test);
        let site = |n: &Node| json!({"path": self.shown(&n.0), "definition": n.1});
        let test = |n: &Node| json!({"path": self.shown(&n.0), "test": n.1});
        let mut answer = object(json!({
            "definition": of,
            "dependents": uses.iter().map(shown).collect::<Vec<_>>(),
            "sites": uses.iter().map(site).collect::<Vec<_>>(),
            "tests": tests.iter().map(test).collect::<Vec<_>>(),
            "source": asked.source(),
        }));
        gaps.tell(&mut answer);
        Ok(answer)
    }

    fn changed_since(&mut self, request: &Map<String, Value>) -> Answer {
        let snapshot = |name: &str| request.get(name).and_then(Value::as_object).cloned();
        let (Some(before), Some(after)) = (snapshot("before"), snapshot("after")) else {
            return Err(Refusal::new("bad-snapshot", "before and after must be objects"));
        };
        let named = |which: &str, r: Refusal| Refusal { message: format!("{which}: {}", r.message), ..r };
        let old = self.read(&before).map_err(|r| named("before", r))?;
        let new = self.read(&after).map_err(|r| named("after", r))?;
        Ok(changes(&old, &new, "definitions"))
    }

    fn impact(&mut self, request: &Map<String, Value>) -> Answer {
        let new = self.read(request)?;
        let path = self.locate(&new.shown)?;
        let old = match path.exists() {
            true => self.on_disk(&path, &new.shown),
            // A new file changes everything it declares.
            false => Ok(String::new()),
        }?;
        let old = self
            .analysed(&path, old, &new.shown)
            .map_err(|r| Refusal { message: format!("the file as saved: {}", r.message), ..r })?;
        let compared = diff(&old.definitions, &new.definitions);
        let (files, gaps) = self.project();

        let loader = facts::loader_within(&self.root);
        loader.override_source(&path, &new.analysis.program.source);
        let library = Library::new(loader);
        let mut diagnostics = Vec::new();
        let mut new_in = |before: &Read, after: &Read| {
            let key = |f: &Finding| (f.message.clone(), before.shown.clone());
            let mut known: HashMap<_, usize> = HashMap::new();
            before.mistakes().for_each(|f| *known.entry(key(f)).or_default() += 1);
            for f in after.mistakes() {
                match known.get_mut(&key(f)) {
                    Some(count) if *count > 0 => *count -= 1,
                    _ => diagnostics.push(after.finding(f)),
                }
            }
        };
        new_in(&old, &new);
        for (file, before) in files.iter().filter(|(p, _)| *p != path) {
            let reached = uses(&before.analysis, &path);
            // A `use` that found nothing may find something now.
            if !reached && resolves_as_before(&before.analysis) {
                continue;
            }
            let source = before.analysis.program.source.clone();
            if let Ok(after) = analyse(&library, file, source, &before.shown) {
                new_in(before, &after);
            }
        }
        let mut answer = object(json!({
            "interface_changes": compared.interfaces(),
            "diagnostics": diagnostics,
        }));
        answer.extend(changed(&old, &new, compared, "diff"));
        gaps.tell(&mut answer);
        Ok(answer)
    }

    fn check(&mut self, request: &Map<String, Value>) -> Answer {
        let read = match self.read(request) {
            Err(r) if r.code == "parse-error" => return Ok(unparsed(request, r)),
            read => read?,
        };
        let mistakes: Vec<Value> = read.mistakes().map(|f| read.finding(f)).collect();
        let hole = |h: &Hole| {
            json!({
                "address": h.address,
                "location": {"line": h.fact.pos.line, "col": h.fact.pos.col},
                "required": read.analysis.pretty(&h.fact.required),
            })
        };
        let mut answer = object(json!({
            "diagnostics": mistakes,
            "holes": read.holes.iter().map(hole).collect::<Vec<_>>(),
            "source": read.source(),
        }));
        if request.get("fill").is_some_and(Value::is_object) {
            answer.insert("text".into(), read.analysis.program.source.as_str().into());
        }
        Ok(answer)
    }
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn too_long(relative: &str) -> Refusal {
    let most = LONGEST_SOURCE >> 20;
    Refusal::new("source-read", format!("cannot read '{relative}': it is longer than {most} MiB"))
}

fn analyse(library: &Library, path: &Path, source: String, relative: &str) -> Result<Read, Refusal> {
    if source.len() > LONGEST_SOURCE {
        return Err(too_long(relative));
    }
    let program = Program::document("", Some(path.to_path_buf()), source);
    let analysis = Analysis::with(library.loader.clone(), program).map_err(|(_, f)| {
        Refusal::new("parse-error", f.message.clone()).with(json!({"line": f.line, "hint": f.hint}))
    })?;
    Ok(Read::new(analysis, library, relative.to_string()))
}

/// Whether every `use` still finds what it found when the file was read.
fn resolves_as_before(a: &Analysis) -> bool {
    a.tree.iter().all(|s| match &s.kind {
        StmtKind::Use { path, .. } => {
            let now = a.loader().resolve(path, "", a.program.path.as_deref()).ok().map(|t| t.key());
            now.is_some() && now.as_ref() == a.checked.uses.get(path.as_str())
        }
        _ => true,
    })
}

/// Whether a file reaches another through what it uses.
fn uses(a: &Analysis, path: &Path) -> bool {
    let mut next: Vec<_> = a.checked.uses.values().cloned().collect();
    let mut seen = HashSet::new();
    while let Some(key) = next.pop() {
        if path == Path::new(&*key) || path.parent() == Some(Path::new(&*key)) {
            return true;
        }
        if seen.insert(key.clone()) {
            next.extend(a.loader().module(&key).iter().flat_map(|m| m.checked.uses.values().cloned()));
        }
    }
    false
}

fn fill_holes(read: &Read, fill: &Map<String, Value>) -> Result<String, Refusal> {
    let program = &read.analysis.program;
    let mut edits = Vec::new();
    for (at, with) in fill {
        let Some(with) = with.as_str() else {
            return Err(Refusal::new("bad-request", format!("what goes in the hole at '{at}' must be a string")));
        };
        let hole = read.hole(Some(at))?;
        let place = program.at(hole.fact.pos.line, hole.fact.pos.col);
        if program.chars.get(place) != Some(&'?') {
            return Err(Refusal::new("unknown-hole", format!("the hole at '{at}' cannot be filled in place")));
        }
        if edits.iter().any(|(p, _)| *p == place) {
            return Err(Refusal::new("bad-request", format!("two answers for the hole at '{}'", hole.address)));
        }
        edits.push((place, with));
    }
    edits.sort_by_key(|(place, _)| *place);
    let (mut out, mut from) = (String::new(), 0);
    for (place, with) in edits {
        out += &program.text(from, place);
        out += with;
        from = place + 1;
    }
    Ok(out + &program.text(from, program.chars.len()))
}

/// The one mistake of a file that does not parse.
fn unparsed(request: &Map<String, Value>, refusal: Refusal) -> Map<String, Value> {
    let details = refusal.details.unwrap_or_default();
    let path = request.get("path").and_then(Value::as_str).unwrap_or(MAIN_FILE);
    let mistake = json!({
        "line": details["line"],
        "col": 0,
        "end": 0,
        "message": refusal.message,
        "hint": details["hint"],
        "path": path,
        "definition": null,
    });
    object(json!({"diagnostics": [mistake], "holes": [], "source": {"path": path}}))
}

fn wanted(request: &Map<String, Value>) -> Result<&str, Refusal> {
    text(request, "of")?.ok_or_else(|| Refusal::new("bad-request", "name a definition with 'of'"))
}

fn data(read: &Read, ty: &monty_check::Ty) -> Value {
    types::data(ty, &|t| read.analysis.pretty(t))
}

fn public(all: &Definitions) -> impl Iterator<Item = &Definition> {
    all.all.iter().filter(|d| !d.name.starts_with('_'))
}

fn declared(d: &Definition, data: Value) -> Value {
    let mut out = json!({"kind": d.kind, "name": d.name, "type": d.text, "type_data": data});
    if !d.needs.is_empty() {
        out["needs"] = json!(d.needs);
    }
    if let Some(doc) = &d.doc {
        out["doc"] = doc.as_str().into();
    }
    if !d.members.is_empty() {
        let member = |(name, text): &(String, String)| json!({"name": name, "type": text});
        out["members"] = d.members.iter().map(member).collect::<Vec<_>>().into();
    }
    out
}

fn changes(old: &Read, new: &Read, key: &str) -> Map<String, Value> {
    changed(old, new, diff(&old.definitions, &new.definitions), key)
}

fn changed(old: &Read, new: &Read, diff: Diff, key: &str) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert(key.into(), diff.definitions.into());
    out.insert("tests".into(), diff.tests.into());
    out.insert("statements_changed".into(), diff.statements.into());
    out.insert("before_hash".into(), old.hash.as_str().into());
    out.insert("after_hash".into(), new.hash.as_str().into());
    out
}

fn describe() -> Answer {
    let query = |(name, what, fields): &(&str, &str, &[&str])| {
        (name.to_string(), json!({"description": what, "runs_code": false, "fields": fields}))
    };
    let queries: Map<String, Value> = QUERIES.iter().map(query).collect();
    Ok(object(json!({
        "queries": queries,
        "limits": {"request": LONGEST_REQUEST, "source": LONGEST_SOURCE, "files": MOST_FILES},
    })))
}

/// The files a question about the project could not look at.
struct Gaps {
    unread: Vec<Value>,
    too_many: bool,
}

impl Gaps {
    fn tell(self, answer: &mut Map<String, Value>) {
        let whole = self.unread.is_empty() && !self.too_many;
        answer.insert("complete".into(), whole.into());
        if !self.unread.is_empty() {
            answer.insert("unread".into(), self.unread.into());
        }
    }
}

// ── keeping to a budget ────────────────────────────────────────────────

/// What an answer gives up first, a list at a time from its end.
const SPARE: &[&str] = &[
    "diff", "tests", "scope", "sites", "dependents", "paths", "candidates", "definitions", "holes", "unread",
    "diagnostics",
];

fn size(value: &Value) -> usize {
    value.to_string().len()
}

fn trimmed(answer: Map<String, Value>, most: usize) -> Value {
    let mut out = Value::Object(answer);
    let mut now = size(&out);
    for key in SPARE {
        if now <= most {
            return out;
        }
        let Some(items) = out.get_mut(*key).and_then(Value::as_array_mut) else { continue };
        let mut cut = false;
        while now > most {
            let Some(last) = items.pop() else { break };
            now -= size(&last) + usize::from(!items.is_empty());
            cut = true;
        }
        if cut {
            out["complete"] = false.into();
            now = size(&out);
        }
    }
    if now > most {
        out["complete"] = false.into();
        if let Some(fields) = out.as_object_mut() {
            fields.remove("type_data");
        }
        if let Some(source) = out.get_mut("source").and_then(Value::as_object_mut) {
            source.remove("path");
        }
    }
    out
}

// ── commands ───────────────────────────────────────────────────────────

fn open(root: Option<&String>) -> Result<Mentat, i32> {
    Mentat::new(Path::new(root.map_or(".", |r| r))).map_err(|why| {
        complain!("error: {why}");
        2
    })
}

/// `monty mentat`, a request on each line.
pub fn serve(root: Option<&String>) -> i32 {
    follow_owner();
    let mut mentat = match open(root) {
        Ok(mentat) => mentat,
        Err(status) => return status,
    };
    let mut input = std::io::stdin().lock();
    loop {
        let reply = match lines::next(&mut input, LONGEST_REQUEST) {
            Ok(Line::End) | Err(_) => return 0,
            Ok(Line::TooLong) => {
                Refusal::new("bad-request", format!("a request is at most {} MiB", LONGEST_REQUEST >> 20)).json()
            }
            Ok(Line::Text(line)) => match serde_json::from_slice(&line) {
                Ok(request) => mentat.ask(&request),
                Err(e) => Refusal::new("malformed-json", e.to_string()).json(),
            },
        };
        let mut out = std::io::stdout().lock();
        if out.write_all((reply.to_string() + "\n").as_bytes()).and_then(|()| out.flush()).is_err() {
            return BROKEN_PIPE;
        }
    }
}

/// `monty ask`, one request.
pub fn ask(request: &str, root: Option<&String>) -> i32 {
    let mut mentat = match open(root) {
        Ok(mentat) => mentat,
        Err(status) => return status,
    };
    let reply = match serde_json::from_str(request) {
        Ok(request) => mentat.ask(&request),
        Err(e) => Refusal::new("malformed-json", e.to_string()).json(),
    };
    say!("{reply}");
    if reply["ok"] == true { 0 } else { 1 }
}

/// `monty diff`, which gives 0 when nothing changed and 1 when something did.
pub fn compare(before: &str, after: &str, as_json: bool) -> i32 {
    match differences(before, after) {
        Err(why) => {
            complain!("error: {why}");
            2
        }
        Ok(answer) => {
            let list = |key: &str| answer[key].as_array().cloned().unwrap_or_default();
            let same = list("definitions").is_empty() && list("tests").is_empty() && answer["statements_changed"] == false;
            if as_json {
                say!("{answer}");
            } else {
                print_changes(&list("definitions"), &list("tests"), answer["statements_changed"] == true);
            }
            i32::from(!same)
        }
    }
}

fn print_changes(definitions: &[Value], tests: &[Value], statements: bool) {
    let side = |v: &Value, otherwise: &str| v.as_str().unwrap_or(otherwise).to_string();
    let signature = |v: &Value| {
        let needs: Vec<&str> = v["needs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let told = needs.is_empty() || side(&v["type"], "").contains(" needs {");
        let needs = if told { String::new() } else { format!(" needs {{ {} }}", needs.join(", ")) };
        format!("{}{needs}", side(&v["type"], ""))
    };
    for c in definitions {
        say!("{}: {} -> {}", side(&c["change"], ""), side(&c["before"], "<added>"), side(&c["after"], "<removed>"));
        if c["was"].is_object() {
            say!("  was {}\n  now {}", signature(&c["was"]), signature(&c["now"]));
        }
    }
    for t in tests {
        say!("test {}: {}", side(&t["change"], ""), side(&t["name"], ""));
    }
    if statements {
        say!("statements: what the file does as it loads has changed");
    }
}

fn differences(before: &str, after: &str) -> Result<Value, String> {
    let real = |name: &str| {
        let path = Path::new(name).canonicalize().map_err(|e| format!("cannot read {name}: {}", reason(&e)))?;
        if path.is_file() { Ok(path) } else { Err(format!("cannot read {name}: it is not a file")) }
    };
    let (old, new) = (real(before)?, real(after)?);
    let shared = old.ancestors().skip(1).find(|dir| new.starts_with(dir)).unwrap_or(Path::new("/"));
    let mut mentat = Mentat::new(shared)?;
    let snapshot = |path: &Path| json!({"path": mentat.shown(path)});
    let request = json!({"ask": "changed-since", "before": snapshot(&old), "after": snapshot(&new)});
    let answer = mentat.ask(&request);
    if answer["ok"] == true {
        return Ok(answer);
    }
    let error = &answer["error"];
    let message = error["message"].as_str().unwrap_or_default();
    let line = error["details"]["line"].as_u64().map(|l| format!(" (line {l})")).unwrap_or_default();
    Err(format!("{message}{line}"))
}
