//! What a file declares, what each declaration rests on, and fingerprints of
//! both. The names come from the checker, so a local that hides a function is
//! never taken for it.

use super::shape::{self, foreign, Shape, Site};
use monty_check::algebra::{pretty, short};
use monty_check::types::FnType;
use monty_check::{Callee, Checked, Loader, Name, OccKind, Ty, Type};
use monty_syntax::ast::*;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

pub fn digest(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// The fingerprint of source, which is taken of its Json spelling.
pub fn source_hash(source: &str) -> String {
    digest(&Value::from(source).to_string())
}

#[derive(Clone, PartialEq)]
pub enum Ref {
    /// Another declaration of the file, by its index.
    Own(usize),
    Import { spec: String, key: Option<Name>, name: String },
}

#[derive(Clone, PartialEq)]
pub struct Hashes {
    pub source: String,
    pub structure: String,
    pub interface: String,
    pub closure: String,
}

impl Hashes {
    pub fn json(&self) -> Value {
        json!({
            "source": self.source,
            "structure": self.structure,
            "interface": self.interface,
            "closure": self.closure,
        })
    }
}

pub struct Definition {
    pub name: String,
    pub kind: &'static str,
    pub ty: Ty,
    /// The type as its author would read it.
    pub text: String,
    pub needs: Vec<String>,
    pub doc: Option<String>,
    /// What its derives wrote, by name, with the type of each.
    pub members: Vec<(String, String)>,
    pub hashes: Hashes,
    /// Everything it mentions, in the order it first does.
    pub refs: Vec<Ref>,
}

/// A test, or a statement that declares nothing.
pub struct Loose {
    pub test: Option<String>,
    pub structure: String,
    pub refs: Vec<Ref>,
}

#[derive(Clone, Copy)]
pub enum Owner {
    Definition(usize),
    Loose(usize),
}

#[derive(Default)]
pub struct Definitions {
    pub all: Vec<Definition>,
    pub loose: Vec<Loose>,
    /// The first line of each statement, with what it holds.
    starts: Vec<(u32, Owner)>,
}

impl Definitions {
    pub fn get(&self, name: &str) -> Option<&Definition> {
        self.all.iter().find(|d| d.name == name)
    }

    /// The statement a line falls in.
    pub fn owner(&self, line: u32) -> Option<Owner> {
        let next = self.starts.partition_point(|(start, _)| *start <= line);
        Some(self.starts[next.checked_sub(1)?].1)
    }

    /// The names a definition goes by, for saying what refers to it.
    pub fn title(&self, r: &Ref) -> String {
        match r {
            Ref::Own(i) => self.all[*i].name.clone(),
            Ref::Import { spec, name, .. } => format!("{spec}::{name}"),
        }
    }
}

/// One file, as the parser and the checker left it.
pub struct File<'a> {
    pub source: &'a str,
    pub tree: &'a [Stmt],
    pub checked: &'a Checked,
    /// What its author calls each type.
    pub names: &'a [(Ty, String)],
}

/// The modules a loader has read, whose own declarations are worked out once.
pub struct Library {
    pub loader: Rc<Loader>,
    known: RefCell<HashMap<Name, Rc<Definitions>>>,
}

impl Library {
    pub fn new(loader: Rc<Loader>) -> Self {
        Library { loader, known: RefCell::default() }
    }

    pub fn module(&self, key: &str) -> Option<Rc<Definitions>> {
        if let Some(found) = self.known.borrow().get(key) {
            return Some(found.clone());
        }
        let module = self.loader.module(key)?;
        let names = crate::lsp::analysis::names(&module.checked);
        let file = File { source: &module.source, tree: &module.tree, checked: &module.checked, names: &names };
        let found = Rc::new(file.definitions(self));
        self.known.borrow_mut().insert(module.key.clone(), found.clone());
        Some(found)
    }
}

/// A declaration before anything is known of the others.
struct Draft {
    name: String,
    kind: &'static str,
    /// The statement, and which of its names this is.
    stmt: usize,
    part: usize,
    site: Site,
}

fn bound(p: &Pattern, out: &mut Vec<(String, Site)>) {
    let mut rest = |r: &Option<Rest>| r.iter().for_each(|r| out.push((r.name.clone(), (r.pos.line, r.pos.col))));
    match &p.kind {
        PatternKind::Bind(name) => out.push((name.clone(), (p.pos.line, p.pos.col))),
        PatternKind::Record(fields, r) => {
            rest(r);
            fields.iter().for_each(|(_, p)| bound(p, out));
        }
        PatternKind::List(items, r) => {
            rest(r);
            items.iter().for_each(|p| bound(p, out));
        }
        PatternKind::Tuple(items) => items.iter().for_each(|p| bound(p, out)),
        PatternKind::Or(options) => options.iter().take(1).for_each(|p| bound(p, out)),
        PatternKind::Wild | PatternKind::Lit(_) | PatternKind::Missing => {}
    }
}

fn drafts(tree: &[Stmt]) -> Vec<Draft> {
    let mut out = Vec::new();
    for (stmt, s) in tree.iter().enumerate() {
        let at = (s.pos.line, s.pos.col);
        let found: Vec<(String, &'static str, Site)> = match &s.kind {
            StmtKind::Let { name, .. } => vec![(name.clone(), "value", at)],
            StmtKind::LetPair { first, second, second_col, .. } => {
                vec![(first.clone(), "value", at), (second.clone(), "value", (s.pos.line, *second_col))]
            }
            StmtKind::LetPattern { pattern, .. } => {
                let mut names = Vec::new();
                bound(pattern, &mut names);
                names.into_iter().map(|(n, at)| (n, "value", at)).collect()
            }
            StmtKind::Fn(f) => vec![(f.sig.name.clone(), "function", (f.sig.pos.line, f.sig.pos.col))],
            StmtKind::NativeFn(sig) => vec![(sig.name.clone(), "native-function", at)],
            StmtKind::NativeType { name } => vec![(name.clone(), "native-type", at)],
            StmtKind::Type { name, .. } => vec![(name.clone(), "type", at)],
            StmtKind::Service(d) => vec![(d.name.clone(), "service", at)],
            StmtKind::Layer(d) => vec![(d.name.clone(), "layer", at)],
            StmtKind::Foreign { decls, .. } => decls
                .iter()
                .map(|d| match d {
                    ForeignDecl::Struct { name, pos, .. } => (name.clone(), "type", (pos.line, pos.col)),
                    ForeignDecl::Fn { name, pos, .. } => (name.clone(), "foreign-function", (pos.line, pos.col)),
                })
                .collect(),
            _ => vec![],
        };
        out.extend(found.into_iter().enumerate().map(|(part, (name, kind, site))| Draft { name, kind, stmt, part, site }));
    }
    out
}

/// Where each statement's own lines begin. The remarks above one belong to it.
fn starts(source: &str, tree: &[Stmt]) -> Vec<usize> {
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let mut floor = 0;
    let mut out = Vec::new();
    for s in tree {
        let first = s.attrs.iter().map(|a| a.pos.line).chain([s.pos.line]).min().unwrap_or(1);
        let mut start = (first.max(1) as usize - 1).min(lines.len());
        while start > floor && (lines[start - 1].trim().is_empty() || lines[start - 1].trim_start().starts_with('#')) {
            start -= 1;
        }
        out.push(start);
        floor = s.pos.line as usize;
    }
    out
}

impl File<'_> {
    pub fn definitions(&self, library: &Library) -> Definitions {
        let written = |s: &&Stmt| !matches!(s.kind, StmtKind::Module { .. });
        let tree: Vec<&Stmt> = self.tree.iter().filter(written).collect();
        let tree: Vec<Stmt> = tree.into_iter().cloned().collect();
        let drafts = drafts(&tree);
        let look = Look::new(self, &tree, &drafts);
        let starts = starts(self.source, &tree);
        let lines: Vec<&str> = self.source.split_inclusive('\n').collect();
        let end = |stmt: usize| starts.get(stmt + 1).copied().unwrap_or(lines.len()).max(starts[stmt]);

        let mut forms = Vec::new();
        for (i, d) in drafts.iter().enumerate() {
            let shape = match &tree[d.stmt].kind {
                StmtKind::Foreign { lib, decls } => foreign(lib, &decls[d.part]),
                _ => shape::stmt(&tree[d.stmt]),
            };
            let (form, refs) = look.form(&shape, Some(i));
            let several = matches!(tree[d.stmt].kind, StmtKind::LetPattern { .. } | StmtKind::LetPair { .. });
            forms.push((digest(&if several { format!("{} of {form}", d.part) } else { form }), refs));
        }
        let closures = closures(&forms, library);
        let mut out = Definitions::default();
        for ((d, (structure, refs)), closure) in drafts.iter().zip(forms).zip(closures) {
            let fragment = lines[starts[d.stmt]..end(d.stmt)].concat();
            out.all.push(self.definition(d, &tree[d.stmt], source_hash(&fragment), structure, closure, refs));
        }
        for (i, s) in tree.iter().enumerate() {
            let owner = match drafts.iter().position(|d| d.stmt == i) {
                Some(first) => Owner::Definition(first),
                None if matches!(s.kind, StmtKind::Use { .. }) => continue,
                None => {
                    let (form, refs) = look.form(&shape::stmt(s), None);
                    let test = if let StmtKind::Test { name, .. } = &s.kind { Some(name.clone()) } else { None };
                    let structure = digest(&form);
                    out.loose.push(Loose { test, structure, refs });
                    Owner::Loose(out.loose.len() - 1)
                }
            };
            out.starts.push((starts[i] as u32 + 1, owner));
        }
        out
    }

    fn pretty(&self, ty: &Ty, but: Option<&str>) -> String {
        let named = |t: &Ty| {
            self.names.iter().find(|(known, _)| known == t).map(|(_, n)| n.clone()).filter(|n| Some(n.as_str()) != but)
        };
        pretty(ty, &named)
    }

    fn definition(
        &self,
        d: &Draft,
        s: &Stmt,
        source: String,
        structure: String,
        closure: String,
        refs: Vec<Ref>,
    ) -> Definition {
        let is_type = matches!(d.kind, "type" | "native-type");
        let value = self.checked.names.iter().find(|(n, ..)| **n == *d.name).filter(|_| !is_type);
        let mention = || {
            let at = |o: &&monty_check::Occ| *o.name == *d.name && (o.def_line, o.def_col) == d.site;
            self.checked.occs.iter().filter(at).find(|o| !is_type || o.kind == OccKind::Type)
        };
        let ty = value.map(|(_, t, _)| t.clone()).or_else(|| mention().map(|o| o.ty.clone()));
        let ty = ty.unwrap_or_else(monty_check::algebra::var);
        let needs: Vec<String> = value.iter().flat_map(|(_, _, ns)| ns.iter().map(|n| short(n).to_string())).collect();
        let text = match &*ty {
            _ if is_type => pretty(&ty, &|_| None),
            Type::Service(service) if d.kind == "service" => {
                let op = |(n, t): &(Name, Ty)| self.pretty(t, None).replacen("fn", &format!("fn {n}"), 1);
                format!("service {{ {} }}", service.ops.iter().map(op).collect::<Vec<_>>().join(", "))
            }
            _ => self.pretty(&ty, None),
        };
        let interface = digest(&self.interface(d, s, &ty, &needs));
        let written = self.tree.iter().find_map(|m| match &m.kind {
            StmtKind::Module { name, body } if *name == d.name => Some(body),
            _ => None,
        });
        let members = written.map(|body| self.members(body)).unwrap_or_default();
        Definition {
            name: d.name.clone(),
            kind: d.kind,
            text,
            needs,
            doc: s.doc.as_ref().map(|d| d.text.clone()),
            members,
            hashes: Hashes { source, structure, interface, closure },
            refs,
            ty,
        }
    }

    /// Everything about a declaration that code using it can notice.
    fn interface(&self, d: &Draft, s: &Stmt, ty: &Ty, needs: &[String]) -> String {
        let attributes = |attrs: &[Attribute]| {
            let one = |a: &Attribute| {
                let args = a.args.iter().map(monty_check::print::expr);
                let named = a.named.iter().map(|(n, e)| format!("{n}: {}", monty_check::print::expr(e)));
                format!("@{}({})", a.name, args.chain(named).collect::<Vec<_>>().join(", "))
            };
            attrs.iter().map(one).collect::<Vec<_>>()
        };
        // Any parameter may be given by name, so the names count. The needs
        // are listed apart, as they are for a layer.
        let callable = |f: &FnType| {
            let bare = Rc::new(Type::Fn(FnType { needs: vec![], ..f.clone() }));
            let bounds = (&f.ordered, &f.written, &f.nums);
            format!("{} from {} {bounds:?}", self.pretty(&bare, None), f.required())
        };
        let text = match (&s.kind, &**ty) {
            (_, Type::Fn(f)) => callable(f),
            (StmtKind::Service(def), Type::Service(service)) => {
                let op = |(sig, (_, t)): (&Signature, &(Name, Ty))| {
                    let ty = if let Type::Fn(f) = &**t { callable(f) } else { self.pretty(t, None) };
                    format!("{} {ty} {:?}", sig.name, attributes(&sig.attrs))
                };
                let ops: Vec<String> = def.ops.iter().zip(&service.ops).map(op).collect();
                format!("{ops:?} default {:?}", def.default)
            }
            (StmtKind::Type { tyvars, .. }, _) => format!("{tyvars:?} {}", self.pretty(ty, Some(&d.name))),
            _ => self.pretty(ty, None),
        };
        json!([d.name, d.kind, text, attributes(&s.attrs), needs]).to_string()
    }

    fn members(&self, body: &[Stmt]) -> Vec<(String, String)> {
        let described = |s: &Stmt| crate::doc::describe(&s.kind, &HashMap::new()).ok().flatten();
        let public = body.iter().filter_map(described).filter(|(n, kind, _)| !n.starts_with('_') && *kind != "type");
        public.map(|(name, _, text)| (name, text)).collect()
    }
}

/// What the names in a file lead to.
struct Look<'a> {
    checked: &'a Checked,
    mentions: HashMap<Site, Vec<(&'a str, Site)>>,
    sites: HashMap<Site, usize>,
    names: HashMap<&'a str, usize>,
    /// Each import by its place and by its alias.
    imports: HashMap<Site, (&'a str, &'a str)>,
}

enum Means {
    Declared(usize),
    Import { spec: String, key: Option<Name>, name: Option<String> },
    Local(Site),
    /// A builtin, or a name nothing declares.
    Free,
}

impl<'a> Look<'a> {
    fn new(file: &File<'a>, tree: &[Stmt], drafts: &'a [Draft]) -> Self {
        let mut mentions: HashMap<Site, Vec<(&str, Site)>> = HashMap::new();
        for o in &file.checked.occs {
            mentions.entry((o.line, o.col)).or_default().push((&o.name, (o.def_line, o.def_col)));
        }
        let count = tree.len();
        let imports = file.tree.iter().take(count + file.tree.len()).filter_map(|s| match &s.kind {
            StmtKind::Use { path, alias } => Some(((s.pos.line, s.pos.col), (path.as_str(), alias.as_str()))),
            _ => None,
        });
        Look {
            checked: file.checked,
            mentions,
            sites: drafts.iter().enumerate().map(|(i, d)| (d.site, i)).collect(),
            names: drafts.iter().enumerate().map(|(i, d)| (d.name.as_str(), i)).collect(),
            imports: imports.collect(),
        }
    }

    fn import(&self, spec: &str, name: Option<&str>) -> Means {
        let key = self.checked.uses.get(spec).cloned();
        Means::Import { spec: spec.to_string(), key, name: name.map(String::from) }
    }

    fn means(&self, name: &str, at: Site) -> Means {
        let found = self.mentions.get(&at).into_iter().flatten().filter(|(n, _)| *n == name);
        // A field is noted as its own declaration, and may start where the
        // name in front of it does.
        let def = found.map(|(_, def)| *def).min_by_key(|def| *def == at);
        let member = name.split_once('.');
        match def {
            Some(def) => {
                if let Some(i) = self.sites.get(&def) {
                    return Means::Declared(*i);
                }
                if let Some((spec, _)) = self.imports.get(&def) {
                    return self.import(spec, member.map(|(_, n)| n));
                }
                if def.0 == 0 { Means::Free } else { Means::Local(def) }
            }
            None => {
                let head = member.map_or(name, |(h, _)| h);
                if let Some((spec, _)) = self.imports.values().find(|(_, alias)| *alias == head) {
                    return self.import(spec, member.map(|(_, n)| n));
                }
                self.names.get(name).map_or(Means::Free, |i| Means::Declared(*i))
            }
        }
    }

    /// A definition's syntax with its own names numbered, and what it mentions.
    fn form(&self, shape: &Shape, own: Option<usize>) -> (String, Vec<Ref>) {
        let mut form = Form { look: self, own, refs: vec![], locals: HashMap::new(), out: String::new() };
        form.write(shape);
        (form.out, form.refs)
    }
}

struct Form<'a> {
    look: &'a Look<'a>,
    own: Option<usize>,
    refs: Vec<Ref>,
    locals: HashMap<Site, usize>,
    out: String,
}

impl Form<'_> {
    fn local(&mut self, at: Site) {
        let next = self.locals.len();
        let n = *self.locals.entry(at).or_insert(next);
        self.out += &format!("${n} ");
    }

    fn refer(&mut self, r: Ref) {
        let known = self.refs.iter().position(|x| *x == r).unwrap_or_else(|| {
            self.refs.push(r);
            self.refs.len() - 1
        });
        self.out += &format!("@{known} ");
    }

    fn declared(&mut self, i: usize) {
        if Some(i) == self.own { self.out += "self " } else { self.refer(Ref::Own(i)) }
    }

    fn name(&mut self, name: &str, at: Site) {
        match self.look.means(name, at) {
            Means::Declared(i) => self.declared(i),
            Means::Import { spec, key, name } => self.refer(Ref::Import { spec, key, name: name.unwrap_or_default() }),
            Means::Local(def) => self.local(def),
            Means::Free => self.out += &format!("{name} "),
        }
    }

    fn write(&mut self, shape: &Shape) {
        match shape {
            Shape::Nothing => self.out += "- ",
            Shape::Text(s) => self.out += &format!("{} ", Value::from(s.as_str())),
            Shape::List(items) => {
                self.out += "[";
                items.iter().for_each(|x| self.write(x));
                self.out += "] ";
            }
            Shape::Bind(at) => match self.look.sites.get(at) {
                Some(i) => self.declared(*i),
                None => self.local(*at),
            },
            Shape::Name(name, at) => self.name(name, *at),
            Shape::Node { tag, id, fields } => {
                self.out += &format!("({tag} ");
                let skip = self.reaches(id.as_ref(), fields);
                fields.iter().skip(skip).for_each(|(_, x)| self.write(x));
                self.out += ") ";
            }
        }
    }

    /// Reads `fees.fee` as one mention of what the module declares, and a
    /// package function called with a dot as a mention of the function. Gives
    /// the number of fields that said so.
    fn reaches(&mut self, id: Option<&NodeId>, fields: &[(&'static str, Shape)]) -> usize {
        let [("obj", Shape::Node { tag: "name", fields: inner, .. }), (_, Shape::Text(member)), ..] = fields else {
            return self.method(id);
        };
        let Some((_, Shape::Name(name, at))) = inner.first() else { return 0 };
        match self.look.means(name, *at) {
            Means::Import { spec, key, .. } => {
                self.refer(Ref::Import { spec, key, name: member.clone() });
                2
            }
            _ => self.method(id),
        }
    }

    fn method(&mut self, id: Option<&NodeId>) -> usize {
        if let Some(Callee::Function { module, name }) = id.and_then(|id| self.look.checked.calls.get(id)) {
            match self.look.names.get(&**name) {
                Some(i) if module.is_empty() => self.declared(*i),
                _ => {
                    let spec = self.look.checked.uses.iter().find(|(_, key)| *key == module).map(|(spec, _)| spec.to_string());
                    let spec = spec.unwrap_or_else(|| short(module).to_string());
                    self.refer(Ref::Import { spec, key: Some(module.clone()), name: name.to_string() });
                }
            }
        }
        0
    }
}

/// A structure with the fingerprints of what it mentions, in order.
fn resting(structure: &str, refs: &[Ref], library: &Library, own: &dyn Fn(usize) -> String) -> String {
    let one = |r: &Ref| match r {
        Ref::Own(i) => own(*i),
        Ref::Import { spec, key, name } => {
            let found = key.as_ref().and_then(|k| library.module(k));
            let closure = found.and_then(|m| m.get(name).map(|d| d.hashes.closure.clone()));
            closure.unwrap_or_else(|| digest(&format!("{spec}::{name}")))
        }
    };
    let rests: Vec<String> = refs.iter().map(one).collect();
    digest(&format!("{structure} {}", rests.join(" ")))
}

/// How often a group that calls itself is gone over. Each round tells apart
/// members that differ one call further away.
const ROUNDS: usize = 64;

fn closures(forms: &[(String, Vec<Ref>)], library: &Library) -> Vec<String> {
    let mut out: Vec<String> = forms.iter().map(|(s, _)| s.clone()).collect();
    for group in groups(forms) {
        for _ in 0..group.len().min(ROUNDS) {
            let round: Vec<String> =
                group.iter().map(|i| resting(&forms[*i].0, &forms[*i].1, library, &|j| out[j].clone())).collect();
            group.iter().zip(round).for_each(|(i, hash)| out[*i] = hash);
        }
    }
    out
}

/// The declarations that reach each other, each group after the ones it
/// rests on.
fn groups(forms: &[(String, Vec<Ref>)]) -> Vec<Vec<usize>> {
    struct Walk<'a> {
        forms: &'a [(String, Vec<Ref>)],
        /// The order each was met in, and the earliest one it leads back to.
        met: Vec<Option<usize>>,
        low: Vec<usize>,
        stack: Vec<usize>,
        count: usize,
        out: Vec<Vec<usize>>,
    }
    fn visit(w: &mut Walk, at: usize) {
        (w.met[at], w.low[at]) = (Some(w.count), w.count);
        w.count += 1;
        w.stack.push(at);
        for r in &w.forms[at].1 {
            let Ref::Own(next) = r else { continue };
            match w.met[*next] {
                None => {
                    visit(w, *next);
                    w.low[at] = w.low[at].min(w.low[*next]);
                }
                Some(order) if w.stack.contains(next) => w.low[at] = w.low[at].min(order),
                Some(_) => {}
            }
        }
        if w.met[at] == Some(w.low[at]) {
            let from = w.stack.iter().position(|i| *i == at).unwrap_or(0);
            let group = w.stack.split_off(from);
            w.out.push(group);
        }
    }
    let n = forms.len();
    let mut w = Walk { forms, met: vec![None; n], low: vec![0; n], stack: vec![], count: 0, out: vec![] };
    for i in 0..n {
        if w.met[i].is_none() {
            visit(&mut w, i);
        }
    }
    w.out
}

// ── two versions ───────────────────────────────────────────────────────

pub struct Diff {
    pub definitions: Vec<Value>,
    /// Each test that is new, gone or says something else.
    pub tests: Vec<Value>,
    /// Whether what the file does as it loads has changed.
    pub statements: bool,
}

impl Diff {
    pub fn interfaces(&self) -> Vec<String> {
        let open = |c: &&Value| matches!(c["change"].as_str(), Some("interface" | "renamed" | "removed" | "added"));
        let name = |c: &Value| c["after"].as_str().or(c["before"].as_str()).unwrap_or_default().to_string();
        let mut out: Vec<String> = self.definitions.iter().filter(open).map(name).collect();
        out.sort();
        out
    }
}

pub fn diff(old: &Definitions, new: &Definitions) -> Diff {
    let names = |d: &Definitions| d.all.iter().map(|d| d.name.clone()).collect::<BTreeSet<_>>();
    let (before, after) = (names(old), names(new));
    let mut added: Vec<&String> = after.difference(&before).collect();
    let mut moved: HashMap<&str, &str> = HashMap::new();
    let mut removed = Vec::new();
    for name in before.difference(&after) {
        let Some(gone) = old.get(name) else { continue };
        let same = |n: &&String| new.get(n).is_some_and(|d| d.hashes.structure == gone.hashes.structure && d.kind == gone.kind);
        match added.iter().position(|n| same(&n)) {
            Some(i) => {
                moved.insert(name, added.remove(i));
            }
            None => removed.push(name),
        }
    }
    let titles = |d: &Definitions, refs: &[Ref]| refs.iter().map(|r| d.title(r)).collect::<Vec<_>>();
    let same_refs = |a: &[Ref], b: &[Ref]| {
        let then: Vec<String> =
            titles(old, a).into_iter().map(|t| moved.get(t.as_str()).map_or(t.clone(), |n| n.to_string())).collect();
        then == titles(new, b)
    };
    let entry = |a: Option<&Definition>, b: Option<&Definition>, change: &str| {
        let mut hashes = Map::new();
        a.iter().for_each(|d| drop(hashes.insert("before".into(), d.hashes.json())));
        b.iter().for_each(|d| drop(hashes.insert("after".into(), d.hashes.json())));
        let mut out = json!({"before": a.map(|d| &d.name), "after": b.map(|d| &d.name), "change": change, "hashes": hashes});
        if let (Some(a), Some(b)) = (a, b) {
            if a.text != b.text || a.needs != b.needs {
                out["was"] = signature(a);
                out["now"] = signature(b);
            }
        }
        out
    };
    let mut definitions = Vec::new();
    for name in before.intersection(&after) {
        let (Some(a), Some(b)) = (old.get(name), new.get(name)) else { continue };
        let change = if a.hashes.interface != b.hashes.interface {
            "interface"
        } else if a.hashes.structure != b.hashes.structure || !same_refs(&a.refs, &b.refs) {
            "implementation"
        } else if a.hashes.closure != b.hashes.closure {
            "dependency"
        } else if a.hashes.source != b.hashes.source {
            "spelling"
        } else {
            continue;
        };
        definitions.push(entry(Some(a), Some(b), change));
    }
    let mut renamed: Vec<_> = moved.iter().collect();
    renamed.sort();
    definitions.extend(renamed.into_iter().map(|(a, b)| entry(old.get(a), new.get(b), "renamed")));
    definitions.extend(removed.iter().map(|n| entry(old.get(n), None, "removed")));
    definitions.extend(added.iter().map(|n| entry(None, new.get(n), "added")));

    let of = |d: &'_ Definitions, name: &str| d.loose.iter().position(|l| l.test.as_deref() == Some(name));
    let tests = |d: &Definitions| d.loose.iter().filter_map(|l| l.test.clone()).collect::<BTreeSet<_>>();
    let same = |a: &Loose, b: &Loose| a.structure == b.structure && same_refs(&a.refs, &b.refs);
    let changed = |name: &String| {
        let change = match (of(old, name), of(new, name)) {
            (Some(a), Some(b)) if same(&old.loose[a], &new.loose[b]) => return None,
            (Some(_), Some(_)) => "implementation",
            (Some(_), None) => "removed",
            _ => "added",
        };
        Some(json!({"name": name, "change": change}))
    };
    let tests: Vec<Value> = tests(old).union(&tests(new)).filter_map(changed).collect();
    let plain = |d: &'_ Definitions| d.loose.iter().enumerate().filter(|(_, l)| l.test.is_none()).map(|(i, _)| i).collect::<Vec<_>>();
    let (a, b) = (plain(old), plain(new));
    let statements = a.len() != b.len() || !a.iter().zip(&b).all(|(a, b)| same(&old.loose[*a], &new.loose[*b]));
    Diff { definitions, tests, statements }
}

pub fn signature(d: &Definition) -> Value {
    json!({"type": d.text, "needs": d.needs})
}

/// Everything that leads to one of `found` in a graph of who mentions what.
pub fn reaching<T: std::hash::Hash + Eq + Clone>(reverse: &HashMap<T, Vec<T>>, from: &T, all: bool) -> HashSet<T> {
    let mut out: HashSet<T> = HashSet::new();
    let mut next = vec![from.clone()];
    while let Some(at) = next.pop() {
        for user in reverse.get(&at).into_iter().flatten() {
            if out.insert(user.clone()) && all {
                next.push(user.clone());
            }
        }
    }
    out
}
