//! The checker's state, its entry points and its statements. The rest of
//! `impl Checker` is split by what it types: `expr`, `calls`, `builtins`,
//! `patterns`, `annotate` and `services`.

use crate::algebra::{self, contains_param, erase, list, nil, stream, text, var, widen, Subst};
use crate::beside::alone;
use crate::effects::{DefId, Effects, Span, TOP};
use crate::exhaustive::check_match;
use crate::loader::{Loader, Module, Target};
use crate::narrow::Narrowed;
use crate::pred::{literal_misfit, Const};
use crate::print;
use crate::recursion::{ties, Tie};
use crate::services::{prelude, Prelude};
use crate::shares::Use;
use crate::types::*;
use crate::writes::{Ended, Facts, Ran, Site, Writes};
use crate::{Built, Callee, Checked, Diag, HoleFact, Occ, OccKind};
use monty_syntax::ast::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) const EVIDENCE_HINT: &str = "if p(d) > 0.9 { } or if (d) @ 0.9 { }";
pub(crate) const JSON_HINT: &str = "raw as Receipt, or let value, issues = raw as Receipt";

/// How often one file may be read. Each reading after the first knows more
/// writes than the one before it, and code that needs a third is rare.
const WALKS: usize = 5;

/// A name in scope, and where it was declared.
#[derive(Debug, Clone)]
pub struct Binding {
    pub ty: Ty,
    /// The type before a test or an assignment narrowed it.
    pub(crate) declared: Option<Ty>,
    pub line: u32,
    pub col: u32,
    pub end: u32,
    /// The services that using this name reaches.
    pub needs: Vec<Name>,
    /// The function this name holds, while its needs are still unknown.
    pub(crate) def: Option<DefId>,
    /// A loop's own copy of a table row, where a write would be lost.
    pub(crate) row_copy: bool,
    /// The type came from the value, with none written beside it.
    pub(crate) inferred: bool,
    /// What calling it can write, for a function whose body is elsewhere.
    pub(crate) writes: Option<Rc<Writes>>,
    /// The function this is a parameter of.
    pub(crate) param: Option<DefId>,
    /// What the function does to each value it is handed, see `shares`. None
    /// when nobody can see into it.
    pub(crate) uses: Option<Rc<[Use]>>,
}

impl Binding {
    pub(crate) fn new(ty: Ty, at: Span) -> Self {
        Binding {
            ty,
            declared: None,
            line: at.line,
            col: at.col,
            end: at.end,
            needs: vec![],
            def: None,
            row_copy: false,
            inferred: false,
            writes: None,
            param: None,
            uses: None,
        }
    }
}

pub(crate) type Scope = FxHashMap<Name, Binding>;

/// The declared types, in the order they were written. The first name for a
/// type is the one a message uses.
#[derive(Debug, Clone, Default)]
pub(crate) struct TypeDefs {
    pub defs: Vec<TypeDef>,
    index: FxHashMap<Name, usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct TypeDef {
    pub name: Name,
    /// Not empty for a generic alias, whose type holds them as parameters.
    pub tyvars: Vec<Name>,
    pub ty: Ty,
    pub site: Span,
}

impl TypeDefs {
    pub fn get(&self, name: &str) -> Option<&TypeDef> {
        self.index.get(name).map(|i| &self.defs[*i])
    }

    pub fn set(&mut self, def: TypeDef) {
        match self.index.get(&def.name) {
            Some(i) => self.defs[*i] = def,
            None => {
                self.index.insert(def.name.clone(), self.defs.len());
                self.defs.push(def);
            }
        }
    }

    fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.defs.retain(|d| keep(&d.name));
        self.index = self.defs.iter().enumerate().map(|(i, d)| (d.name.clone(), i)).collect();
    }
}

/// A function body being checked, or the top level.
pub(crate) struct Frame {
    /// None at the top level.
    pub ret: Option<Ty>,
    /// The element type, when the body yields.
    pub yields: Option<Ty>,
    pub def: DefId,
    /// Services provided around the current expression.
    pub provided: Vec<Name>,
    /// The construct in the way of a yield, innermost last.
    pub blocked: Vec<&'static str>,
    /// How many scopes were open around it.
    pub depth: usize,
}

impl Frame {
    fn top() -> Self {
        Frame { ret: None, yields: None, def: TOP, provided: vec![], blocked: vec![], depth: 0 }
    }
}

/// The type parameters one declaration brings into scope.
#[derive(Default)]
pub(crate) struct TyScope {
    pub types: FxHashMap<Name, Ty>,
    /// The ones that stand for a written-out string.
    pub written: Vec<Name>,
    /// The ones that stand for a list or a column of numbers.
    pub nums: Vec<Name>,
    /// The ones that stand for a number, or a distribution or a column of them.
    pub numeric: Vec<Name>,
}

/// What one walk over a program builds, thrown away before the next.
pub(crate) struct Walk {
    pub out: Checked,
    pub evidence: crate::evidence::Evidence,
    pub subst: Subst,
    /// Variables standing for a parameter written `T: ord`, and its name.
    pub ordered: FxHashMap<u32, Name>,
    pub frames: Vec<Frame>,
    /// The same for one written `T: lit`.
    pub written: FxHashMap<u32, Name>,
    /// And for one written `T: nums`.
    pub nums: FxHashMap<u32, Name>,
    /// The type a filtered table, column or list had before its filter ruled
    /// out what was missing, for a slot that wants that one.
    pub before: FxHashMap<NodeId, Ty>,
    /// What the slot a `Table(...)` is written into says its rows are.
    pub rows: Option<Ty>,
    /// And for one written `T: numeric`.
    pub numeric: FxHashSet<u32>,
    pub tyvars: Vec<TyScope>,
    /// Judging a value whose type is written beside it, so a number written
    /// out there takes the unit it is annotated with. An argument does not,
    /// because its unit is out of sight in the signature, which is where
    /// degrees get passed for radians.
    pub beside: bool,
    /// Judging an argument, which may lose a constraint on one of its parts.
    pub lending: bool,
    pub effects: Effects,
    /// The layer behind each default this program declares.
    pub default_defs: Vec<(Name, DefId)>,
    /// A function being given a name, which costs nothing until it is used.
    pub quiet: Option<NodeId>,
    /// The declaration whose derived module is being checked, and where its
    /// `@derive` is. No reader has the module's source in front of them, so
    /// everything said about it is said there.
    pub inside: Option<(Name, Span)>,
    /// Every `use` that found no working module, by its path and its alias.
    broken: Vec<(String, Name)>,
    /// What each open block declares, and on which line.
    pub ahead: Vec<Vec<(Name, u32)>>,
    /// The expression a string is about to print.
    pub printed: Option<NodeId>,
    /// Each `??` whose default fits only the base of a constrained type.
    pub lenient: FxHashSet<NodeId>,
    /// Whether the loop being checked has a break so far.
    breaks: bool,
    /// What the statement being checked has run so far.
    pub heard: Vec<Ran>,
    /// Every name a test or an assignment has narrowed.
    pub proven: Vec<Name>,
    /// The proofs each call left standing.
    pub trusted: Vec<(Vec<Ran>, Narrowed)>,
    pub ended: Vec<Ended>,
    /// Why something this statement read may be missing.
    pub lapsed: Option<String>,
    /// Every variable assigned, whoever does it.
    pub assigned: FxHashMap<Site, bool>,
    /// What an earlier walk found out about each function.
    pub facts: Option<Rc<Facts>>,
    /// The same from this walk, once it is over.
    pub solved: Option<Rc<Facts>>,
    /// What still holds after the right side of each `and` and `or` has run.
    pub survived: FxHashMap<NodeId, Scope>,
    /// The type of the slot each value went into.
    pub slots: FxHashMap<NodeId, Ty>,
    /// The type of the function behind each call, as that call sees it.
    pub applied: FxHashMap<NodeId, Ty>,
    hooks: Vec<(bool, Block)>,
    tests: FxHashSet<String>,
}

impl Walk {
    fn new() -> Self {
        Walk {
            out: Checked::default(),
            subst: Subst::default(),
            ordered: FxHashMap::default(),
            frames: vec![Frame::top()],
            written: FxHashMap::default(),
            nums: FxHashMap::default(),
            numeric: FxHashSet::default(),
            evidence: Default::default(),
            before: FxHashMap::default(),
            rows: None,
            tyvars: vec![],
            beside: false,
            lending: false,
            effects: Effects::new(),
            default_defs: vec![],
            quiet: None,
            inside: None,
            broken: vec![],
            ahead: vec![],
            printed: None,
            lenient: Default::default(),
            breaks: false,
            heard: vec![],
            proven: vec![],
            trusted: vec![],
            ended: vec![],
            lapsed: None,
            assigned: FxHashMap::default(),
            facts: None,
            solved: None,
            survived: FxHashMap::default(),
            slots: FxHashMap::default(),
            applied: FxHashMap::default(),
            hooks: vec![],
            tests: FxHashSet::default(),
        }
    }
}

/// Checks one file, or a session entry by entry. What an entry declares is
/// there for the next one, unless the entry had a mistake in it.
pub struct Checker {
    pub(crate) path: Option<PathBuf>,
    /// The module's key, or nothing for a program.
    pub(crate) key: Name,
    pub(crate) loader: Rc<Loader>,
    pub(crate) prelude: Option<Rc<Prelude>>,
    pub(crate) scopes: Vec<Scope>,
    pub(crate) types: TypeDefs,
    /// What each `use` brought in, by the name it was given.
    pub(crate) modules: Vec<(Name, Rc<Module>)>,
    /// Services with a default layer, and what that layer needs.
    pub(crate) defaults: Vec<(Name, Vec<Name>)>,
    /// What derives wrote, here and in every package in use.
    pub(crate) derived: Vec<Derived>,
    /// One shared copy of each predicate, since that is what makes two uses of
    /// a constrained type the same type.
    pub(crate) preds: FxHashMap<NodeId, Rc<Expr>>,
    /// The types this entry declares that hold themselves.
    ties: FxHashMap<Name, Tie>,
    /// Inside a constraint, where only the pure builtins exist.
    pub(crate) pure: bool,
    /// More entries are coming, and any of them may declare a layer.
    pub(crate) session: bool,
    pub(crate) w: Walk,
}

/// What a module gives to the files that use it. See `Module`.
pub(crate) struct Exports {
    pub values: Vec<(Name, Binding)>,
    pub types: Vec<(Name, Vec<Name>, Ty)>,
    pub defaults: Vec<(Name, Vec<Name>)>,
    pub derived: Vec<(Name, Vec<(Name, Binding)>)>,
}

/// What the derives above one declaration wrote.
#[derive(Debug, Clone)]
pub(crate) struct Derived {
    /// The identity of the type or service.
    pub id: Name,
    /// Every name in the module, those that stay inside included.
    pub scope: Scope,
}

impl Derived {
    pub fn get(&self, name: &str) -> Option<&Binding> {
        self.scope.get(name).filter(|b| public(name, b))
    }

    fn values(&self) -> Vec<(Name, Binding)> {
        let mut out: Vec<_> = self.scope.iter().filter(|(n, b)| public(n, b)).map(|(n, b)| (n.clone(), b.clone())).collect();
        out.sort_by_key(|(_, b)| (b.line, b.col));
        out
    }

    pub fn module(&self) -> Ty {
        let values = self.values().into_iter().map(|(n, b)| (n, b.ty)).collect();
        Rc::new(Type::Module(Rc::new(ModuleType { name: self.id.clone(), values })))
    }
}

/// A package the module uses is its own affair, like a name with a leading
/// underscore.
fn public(name: &str, b: &Binding) -> bool {
    !name.starts_with('_') && !matches!(*b.ty, Type::Module(_))
}

/// What a session has declared so far.
pub struct Snapshot(Saved);

type Saved = (Scope, TypeDefs, Vec<(Name, Rc<Module>)>, Vec<(Name, Vec<Name>)>, Vec<Derived>);

impl Checker {
    /// `path` is the file being checked, which `use` paths are relative to.
    pub fn new(path: Option<PathBuf>, loader: Rc<Loader>) -> Self {
        Self::build(path, "".into(), loader, Some(prelude()))
    }

    /// A checker for the source of a package that ships in the binary, whose
    /// own tests need its native functions.
    pub fn shipped(name: &str, loader: Rc<Loader>) -> Self {
        let target = Target::Shipped(name.into());
        Self::for_module(target.key(), &target, loader)
    }

    pub(crate) fn for_module(key: Name, target: &Target, loader: Rc<Loader>) -> Self {
        let path = match target {
            Target::Path(p) => Some(p.clone()),
            Target::Shipped(_) => None,
        };
        Self::build(path, key, loader, Some(prelude()))
    }

    pub(crate) fn build(path: Option<PathBuf>, key: Name, loader: Rc<Loader>, prelude: Option<Rc<Prelude>>) -> Self {
        Checker {
            path,
            key,
            loader,
            prelude,
            scopes: vec![Scope::default()],
            types: TypeDefs::default(),
            modules: vec![],
            defaults: vec![],
            derived: vec![],
            preds: FxHashMap::default(),
            ties: FxHashMap::default(),
            pure: false,
            session: false,
            w: Walk::new(),
        }
    }

    /// A checker for entries that come one after another.
    pub fn session(path: Option<PathBuf>, loader: Rc<Loader>) -> Self {
        Checker { session: true, ..Self::new(path, loader) }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn loader(&self) -> &Rc<Loader> {
        &self.loader
    }

    /// Checks a program, or the next entry of a session.
    pub fn check(&mut self, stmts: &[Stmt]) -> Checked {
        let saved = self.save();
        let mut out = self.walk(stmts);
        out.names = self.scopes[0].iter().map(|(n, b)| (n.clone(), b.ty.clone(), b.needs.clone())).collect();
        out.names.sort_by(|a, b| a.0.cmp(&b.0));
        if out.diags.is_empty() {
            for t in out.types.values_mut().chain(out.targets.values_mut()).chain(out.coercions.values_mut()) {
                *t = erase(&self.w.subst.resolve(t));
            }
        } else {
            self.restore(saved);
        }
        for occ in &mut out.occs {
            occ.ty = self.w.subst.resolve(&occ.ty);
        }
        for hole in &mut out.holes {
            hole.required = self.w.subst.resolve(&hole.required);
            for (_, t) in &mut hole.scope {
                *t = self.w.subst.resolve(t);
            }
        }
        let derived = self.derived.iter_mut().flat_map(|d| d.scope.values_mut());
        self.scopes[0].values_mut().chain(derived).for_each(|b| b.def = None);
        self.w = Walk::new();
        out
    }

    /// Takes back what these names were declared as, so that a later entry
    /// which mentions one is told that nothing declares it.
    pub fn forget(&mut self, names: &[String]) {
        let gone = |n: &str| names.iter().any(|g| g == n);
        let ids: Vec<Name> = names.iter().flat_map(|n| [self.identity(n), self.service_identity(n)]).collect();
        self.scopes[0].retain(|n, _| !gone(n));
        self.types.retain(|n| !gone(n));
        self.modules.retain(|(n, _)| !gone(n));
        self.defaults.retain(|(id, _)| !ids.contains(id));
        self.derived.retain(|d| !ids.contains(&d.id));
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot(self.save())
    }

    pub fn go_back(&mut self, to: Snapshot) {
        self.restore(to.0);
    }

    fn save(&self) -> Saved {
        (self.scopes[0].clone(), self.types.clone(), self.modules.clone(), self.defaults.clone(), self.derived.clone())
    }

    fn restore(&mut self, saved: Saved) {
        (self.scopes[0], self.types, self.modules, self.defaults, self.derived) = saved;
    }

    /// The packages an entry reaches without naming them in a `use`. A name
    /// nothing declares and a package answers to is one. Files stay explicit,
    /// so this is for a session and for `monty eval`.
    pub fn autouse(&mut self, stmts: &[Stmt]) -> Vec<String> {
        let saved = self.save();
        let out = self.walk(stmts);
        self.w = Walk::new();
        self.restore(saved);
        let mut found: Vec<String> = out
            .diags
            .iter()
            .filter_map(|d| d.message.strip_prefix("unknown name '")?.strip_suffix('\''))
            .filter(|n| self.loader.resolve(n, &self.key, self.path.as_deref()).is_ok())
            .map(String::from)
            .collect();
        found.sort();
        found.dedup();
        found
    }

    fn walk(&mut self, stmts: &[Stmt]) -> Checked {
        self.preds.clear();
        self.forget_derived(stmts);
        self.tie_types(stmts);
        // Every name at the top level is declared before anything is checked,
        // so a function may call one below it. Twice, because a declaration
        // can lean on another, and the second round sees what the first found.
        // Mistakes wait for the real pass, which reports them in order.
        for _ in 0..2 {
            for stmt in stmts {
                self.declare_ahead(stmt);
            }
            self.settle();
        }
        let mut effects = std::mem::replace(&mut self.w, Walk::new()).effects;
        // The same ids serve the real pass, so a call to a function further
        // down points at the body it is about to have.
        let saved = self.save();
        let mut facts = None;
        for again in (0..WALKS).rev() {
            effects.forget();
            self.w = Walk::new();
            (self.w.effects, self.w.facts) = (effects, facts);
            for stmt in stmts {
                self.stmt(stmt);
            }
            facts = self.learned().filter(|_| again > 0);
            if facts.is_none() {
                break;
            }
            effects = std::mem::take(&mut self.w.effects);
            self.restore(saved.clone());
        }
        self.w.effects.solve();
        let before = self.w.out.diags.len();
        self.report_effects();
        if self.w.out.diags.is_empty() {
            self.check_shares(stmts);
            self.w.out.disconnected = self.w.evidence.disconnected();
        }
        if self.w.out.diags.len() > before {
            self.w.out.diags.sort_by_key(|d| d.line);
        }
        self.settle();
        self.settle_writes();
        std::mem::take(&mut self.w.out)
    }

    /// Names every type that holds itself before any of them is read, so the
    /// mention inside one has something to stand for.
    fn tie_types(&mut self, stmts: &[Stmt]) {
        self.ties = ties(stmts);
        for stmt in stmts {
            let StmtKind::Type { name, .. } = &stmt.kind else { continue };
            let Some(Tie { knot, .. }) = self.ties.get(name.as_str()) else { continue };
            let ty = tied(knot);
            let site = span_of(stmt.pos.line, stmt.pos.col, name);
            self.types.set(TypeDef { name: knot.name.clone(), tyvars: knot.vars.clone(), ty, site });
        }
    }

    /// Writes what the walk learned into the names that outlive it.
    fn settle(&mut self) {
        let Checker { scopes, w, derived, .. } = self;
        for b in scopes[0].values_mut().chain(derived.iter_mut().flat_map(|d| d.scope.values_mut())) {
            b.ty = w.subst.resolve(&b.ty);
            if let Some(def) = b.def {
                b.needs = w.effects.needs(def);
                b.ty = with_needs(&b.ty, &b.needs);
            }
        }
        for b in scopes[0].values_mut() {
            let Type::Module(m) = &*b.ty else { continue };
            if let Some(d) = derived.iter().find(|d| d.id == m.name) {
                b.ty = d.module();
            }
        }
    }

    fn settle_writes(&mut self) {
        let Some(facts) = self.w.solved.take() else { return };
        let Checker { scopes, derived, .. } = self;
        for b in scopes[0].values_mut().chain(derived.iter_mut().flat_map(|d| d.scope.values_mut())) {
            if let Some(writes) = b.def.and_then(|d| facts.defs.get(d)) {
                b.writes = Some(Rc::new(writes.clone()));
            }
        }
    }

    /// A type or service declared again starts without the functions derived
    /// for the one before it.
    fn forget_derived(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            let (name, id) = match &stmt.kind {
                StmtKind::Type { name, .. } => (name, self.identity(name)),
                StmtKind::Service(def) => (&def.name, self.service_identity(&def.name)),
                _ => continue,
            };
            self.derived.retain(|d| d.id != id);
            if self.scopes[0].get(name.as_str()).is_some_and(|b| matches!(&*b.ty, Type::Module(m) if m.name == id)) {
                self.scopes[0].remove(name.as_str());
            }
        }
    }

    /// What the module of derived functions behind a declaration is known by.
    pub(crate) fn derived_id(&self, name: &str) -> Name {
        match self.scopes[0].get(name).map(|b| &*b.ty) {
            Some(Type::Service(s)) => s.name.clone(),
            _ => self.identity(name),
        }
    }

    /// Checks what the derives above a declaration wrote, or only declares it.
    /// It sees the file's own names. What it uses and declares stays inside,
    /// apart from the public names, which the declaration's name leads to.
    fn derived_module(&mut self, at: Pos, name: &str, body: &[Stmt], check: bool) {
        let id = self.derived_id(name);
        let known = self.derived.iter().position(|d| d.id == id).map(|i| self.derived.remove(i));
        let (types, modules) = (self.types.clone(), self.modules.clone());
        self.w.inside = Some((name.into(), at.into()));
        self.w.effects.region = at.line;
        self.scopes.push(known.map(|d| d.scope).unwrap_or_default());
        for stmt in body {
            if check { self.stmt(stmt) } else { self.declare_ahead(stmt) }
        }
        let scope = self.scopes.pop().unwrap_or_default();
        self.w.effects.region = 0;
        self.w.inside = None;
        (self.types, self.modules) = (types, modules);
        let derived = Derived { id, scope };
        // A service's name keeps meaning the service, and `derived_from` finds
        // the rest. A type's name has no other value to be.
        if let Some(def) = self.types.get(name) {
            let binding = Binding::new(derived.module(), def.site);
            self.declare(name, binding);
        }
        self.derived.push(derived);
    }

    /// What a derive wrote under this name for a service. The receiver is
    /// recorded as the module, which is how the compiler tells the two apart.
    pub(crate) fn derived_from(&mut self, obj: &Expr, service: &ServiceType, name: &str) -> Option<Ty> {
        let t = self.derived.iter().find(|d| d.id == service.name && d.get(name).is_some())?.module();
        self.w.out.types.insert(obj.id, t.clone());
        Some(t)
    }

    fn declare_ahead(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Use { .. } | StmtKind::Type { .. } | StmtKind::NativeType { .. } | StmtKind::NativeFn(_)
            | StmtKind::Foreign { .. } | StmtKind::Service(_) => self.stmt(stmt),
            // With its return written down, a function's type needs no body.
            StmtKind::Fn(f) => self.fn_def(f, f.sig.ret.is_none()),
            StmtKind::Layer(l) => {
                self.layer_type(l, stmt.pos);
            }
            StmtKind::Module { name, body } => self.derived_module(stmt.pos, name, body, false),
            _ => {}
        }
    }

    pub(crate) fn exports(self) -> Exports {
        let mut values: Vec<_> = self.scopes.into_iter().next().unwrap_or_default().into_iter().collect();
        values.sort_by_key(|(_, b)| (b.line, b.col));
        for (_, b) in &mut values {
            b.def = None;
            // Another file can assign none of this one's variables, and knows
            // which layers answer there.
            if let Some(w) = b.writes.as_mut().filter(|w| w.asks || !w.vars.is_empty()) {
                let w = Rc::make_mut(w);
                w.vars.clear();
                w.asks = false;
            }
        }
        values.retain(|(n, _)| !n.starts_with('_'));
        let own = self.types.defs.into_iter().filter(|d| !d.name.contains('.') && !d.name.starts_with('_'));
        Exports {
            values,
            types: own.map(|d| (d.name, d.tyvars, d.ty)).collect(),
            defaults: self.defaults,
            derived: self.derived.iter().map(|d| (d.id.clone(), d.values())).collect(),
        }
    }

    /// The type a name at the top level has.
    pub fn type_of(&self, name: &str) -> Option<Ty> {
        self.scopes[0].get(name).map(|b| b.ty.clone())
    }

    /// Every name at the top level.
    pub fn names(&self) -> impl Iterator<Item = (&Name, &Binding)> {
        self.scopes[0].iter()
    }

    /// A type as a message would name it, so an alias keeps its name.
    pub fn pretty(&self, ty: &Ty) -> String {
        let named = |t: &Ty| {
            if let Type::Module(m) = &**t {
                let found = self.modules.iter().find(|(_, x)| x.key == m.name);
                let derived = || self.derived.iter().any(|d| d.id == m.name).then(|| algebra::short(&m.name).to_string());
                return found.map(|(alias, _)| alias.to_string()).or_else(derived);
            }
            // A type that holds itself goes by its name whether or not anything
            // has stepped into it.
            let is = |d: &Ty| *d == *t || matches!(&**d, Type::Rec(..)) && algebra::open(d) == *t;
            if let Some(d) = self.types.defs.iter().find(|d| d.tyvars.is_empty() && is(&d.ty)) {
                return Some(d.name.to_string());
            }
            // Nothing sits under a record in brackets but what the parameters
            // stand for, so naming them ends.
            let Type::Record(_) = &**t else { return None };
            self.types.defs.iter().filter(|d| !d.tyvars.is_empty()).find_map(|d| {
                let found = algebra::instance(&d.ty, &d.tyvars, t)?;
                let args: Vec<_> = d.tyvars.iter().map(|v| self.pretty(&found[v])).collect();
                Some(format!("{}[{}]", d.name, args.join(", ")))
            })
        };
        algebra::pretty(&self.w.subst.fill(ty), &named)
    }

    // ── reporting ──────────────────────────────────────────────────────

    /// Records a mistake. The variable that comes back fits anywhere, so one
    /// mistake is not reported twice.
    pub(crate) fn error(&mut self, at: impl Into<Span>, message: impl Into<String>) -> Ty {
        self.report(at.into(), message.into(), None)
    }

    pub(crate) fn error_try(&mut self, at: impl Into<Span>, message: impl Into<String>, hint: impl Into<String>) -> Ty {
        self.report(at.into(), message.into(), Some(hint.into()))
    }

    fn report(&mut self, at: Span, message: String, hint: Option<String>) -> Ty {
        let (at, message) = match &self.w.inside {
            Some((name, derive)) => (*derive, format!("what @derive wrote for {name} does not check: {message}")),
            None => (at, message),
        };
        let hint = self.lapse(&message).or(hint);
        self.w.out.diags.push(Diag { line: at.line, col: at.col, end: at.end, message, hint, cycle: false });
        var()
    }

    pub(crate) fn occurs(&mut self, at: Span, name: &str, ty: &Ty, def: Span, kind: OccKind) {
        if self.w.inside.is_some() {
            return;
        }
        self.w.out.occs.push(Occ {
            line: at.line,
            col: at.col,
            end: at.end,
            name: name.into(),
            ty: ty.clone(),
            def_line: def.line,
            def_col: def.col,
            def_end: def.end,
            kind,
        });
    }

    // ── scopes ─────────────────────────────────────────────────────────

    pub(crate) fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(name)).or_else(|| {
            let prelude = self.prelude.as_ref().filter(|_| !self.pure)?;
            prelude.values.get(name)
        })
    }

    pub(crate) fn declare(&mut self, name: &str, binding: Binding) {
        self.scopes.last_mut().expect("the top level never closes").insert(name.into(), binding);
    }

    /// Whether a dotted name is one of a module that could not be loaded.
    pub(crate) fn is_lost(&self, name: &str) -> bool {
        name.split_once('.').is_some_and(|(alias, _)| self.w.broken.iter().any(|(_, a)| **a == *alias))
    }

    /// Declares a name, and records that this is where it is defined.
    pub(crate) fn bind(&mut self, name: &str, ty: &Ty, line: u32, col: u32) {
        let at = span_of(line, col, name);
        self.occurs(at, name, ty, at, OccKind::Value);
        self.declare(name, Binding::new(ty.clone(), at));
    }

    pub(crate) fn bind_type(&mut self, name: &str, tyvars: Vec<Name>, ty: Ty, pos: Pos) {
        let site = span_of(pos.line, pos.col, name);
        self.occurs(site, name, &ty, site, OccKind::Type);
        self.types.set(TypeDef { name: name.into(), tyvars, ty, site });
    }

    pub(crate) fn in_scope<R>(&mut self, scope: Scope, f: impl FnOnce(&mut Self) -> R) -> R {
        self.scopes.push(scope);
        let out = f(self);
        self.scopes.pop();
        out
    }

    pub(crate) fn frame(&mut self) -> &mut Frame {
        self.w.frames.last_mut().expect("the top level is always there")
    }

    pub(crate) fn resolve(&self, t: &Ty) -> Ty {
        self.w.subst.resolve(t)
    }

    /// Where a reader would look for `at`.
    pub(crate) fn place(&self, at: Span) -> Span {
        self.w.inside.as_ref().map_or(at, |(_, derive)| *derive)
    }

    /// What a function is called in the path to a service. A derive's private
    /// helper has no name, since no reader could find it.
    pub(crate) fn path_name(&self, name: &str) -> String {
        match &self.w.inside {
            Some(_) if name.starts_with('_') => String::new(),
            Some((outer, _)) => format!("{outer}.{name}"),
            None => name.into(),
        }
    }

    /// Charges the function being checked with everything a name reaches.
    pub(crate) fn mention(&mut self, name: &str, needs: &[Name], def: Option<DefId>, at: Span) {
        let at = self.place(at);
        let frame = self.w.frames.last().expect("the top level is always there");
        if let Some(def) = def {
            return self.w.effects.reach_def(frame.def, def, &frame.provided, at);
        }
        for need in needs {
            self.w.effects.reach_service(frame.def, need.clone(), Some(name.into()), &frame.provided, at);
        }
        needs.iter().for_each(|need| self.runs_service(need));
    }

    /// Charges the function being checked with a direct use of a service.
    pub(crate) fn reach(&mut self, service: &str, at: Span) {
        let at = self.place(at);
        let frame = self.w.frames.last().expect("the top level is always there");
        self.w.effects.reach_service(frame.def, service.into(), None, &frame.provided, at);
        self.runs_service(service);
    }

    // ── fitting a value to a slot ──────────────────────────────────────

    /// Reports `src` where it cannot go. A literal, and a list, record or table
    /// written on the spot, is judged piece by piece, since nothing else can
    /// hold the value and see it change type.
    pub(crate) fn expect(&mut self, node: &Expr, src: &Ty, dst: &Ty, what: &str) {
        self.expect_at(node.into(), node, src, dst, what);
    }

    /// The same for an argument, which may lose a constraint on one of its
    /// parts. `check_shares` then refuses a function that could change it.
    pub(crate) fn expect_lent(&mut self, node: &Expr, src: &Ty, dst: &Ty, what: &str) {
        self.w.lending = true;
        self.expect(node, src, dst, what);
        self.w.lending = false;
    }

    /// The same, for a value whose type is written beside it.
    fn expect_beside(&mut self, node: &Expr, src: &Ty, dst: &Ty, what: &str) {
        self.w.beside = true;
        self.expect(node, src, dst, what);
        self.w.beside = false;
    }

    /// The same, reported somewhere other than the value.
    pub(crate) fn expect_at(&mut self, at: Span, node: &Expr, src: &Ty, dst: &Ty, what: &str) {
        let want = self.resolve(dst);
        if let Some(reason) = self.literal_reason(node, &want) {
            if let Some(reason) = reason {
                let message = format!("{what} wants {}: {reason}", self.pretty(&want));
                self.error(at, message);
            }
            return;
        }
        if self.fits(node, src, &want) {
            return;
        }
        // One bad row of a written table is worth pointing at by itself.
        if let (Some(rows), Type::Table(row)) = (self.table_rows(node), &*want) {
            for item in rows {
                let have = self.type_at(item);
                self.expect(item, &have, row, what);
            }
            return;
        }
        if let Some(whole) = self.given_away(node).filter(|_| self.w.subst.assignable(src, &want)) {
            let (path, want, whole) = (print::expr(node), self.pretty(&want), self.pretty(&whole));
            let hint = format!("a copy keeps what the test found, {{...{path}}}");
            self.error_try(at, format!("{what} wants {want}, and {path} is {whole} to whoever holds it next"), hint);
            return;
        }
        let message = format!("{what} wants {}, got {}", self.pretty(&want), self.pretty(src));
        let hint = self.absent_hint(src, &want).or_else(|| self.leaning_hint(node, &want)).or_else(|| self.annotate_hint(node, src, &want))
            .or_else(|| self.claim_hint(node, src, &want))
            .or_else(|| self.column_hint(node, src, &want));
        self.report(at, message, hint);
    }

    /// A list can be changed in place and a column cannot, so one never stands
    /// in for the other.
    fn column_hint(&mut self, node: &Expr, src: &Ty, want: &Ty) -> Option<String> {
        let (src, want) = (self.w.subst.head(src), self.w.subst.head(want));
        let (Type::Col(have), Type::List(need)) = (&*src, &*want) else { return None };
        let simple = matches!(node.kind, ExprKind::Name(_) | ExprKind::Attr(..) | ExprKind::Call(..) | ExprKind::Index(..));
        (simple && self.w.subst.assignable(have, need)).then(|| format!("{}.list()", print::expr(node)))
    }

    /// The fields a record would need to be the type wanted. A field that may
    /// be missing still has to be written, which is easy to forget.
    fn absent_hint(&self, src: &Ty, want: &Ty) -> Option<String> {
        let (src, want) = (self.w.subst.head(src), self.w.subst.head(want));
        let (Type::Record(have), Type::Record(need)) = (&*src, &*want) else { return None };
        let absent: Vec<_> = need
            .fields
            .iter()
            .filter(|f| f.default.is_none() && !have.fields.iter().any(|h| h.name == f.name))
            .map(|f| format!("{}: {}", f.name, self.pretty(&f.ty)))
            .collect();
        (!absent.is_empty()).then(|| format!("it has no {}", absent.join(", ")))
    }

    /// A name whose value may well have fitted, had its type not been widened
    /// where it was declared. The value can have changed since, so only a type
    /// written there can promise it.
    fn annotate_hint(&mut self, node: &Expr, src: &Ty, want: &Ty) -> Option<String> {
        let ExprKind::Name(name) = &node.kind else { return None };
        if !self.lookup(name)?.inferred {
            return None;
        }
        let wide = algebra::widen_all(want);
        // What may change in place fits only its own type. A filter can have
        // proved more of the elements than the slot asks for.
        let holds = match (&**src, &**want) {
            (Type::Table(a), Type::Table(b)) => match (&*algebra::open(a), &*algebra::open(b)) {
                (Type::Record(a), Type::Record(b)) => {
                    a.fields.len() == b.fields.len()
                        && b.fields.iter().all(|f| a.get(&f.name).is_some_and(|g| self.w.subst.assignable(&g.ty, &f.ty)))
                }
                _ => false,
            },
            (Type::List(a), Type::List(b)) => self.w.subst.assignable(a, b),
            _ => false,
        };
        (holds || self.w.subst.assignable(src, &wide)).then(|| format!("let {name}: {} = ...", self.pretty(want)))
    }

    /// For a value that would fit but for a constraint nobody has shown, or a
    /// unit it never had. One with the wrong unit gets no such advice.
    fn claim_hint(&mut self, node: &Expr, src: &Ty, want: &Ty) -> Option<String> {
        if contains_param(want) || !matches!(**want, Type::Refined(_) | Type::Quantity(_) | Type::Record(_) | Type::List(_)) {
            return None;
        }
        let (have, wide) = (self.resolve(src), algebra::widen_all(want));
        if matches!(*have, Type::Var(_)) || self.refuted(node, want) {
            return None;
        }
        let bare = if erase(&have) == have { erase(&wide) } else { wide };
        let mark = self.w.subst.mark();
        // Part of a record may have been shown already, as when only one field
        // of a new one was worked out.
        let fits = self.w.subst.assignable(&have, &bare) || self.w.subst.lends(&have, &bare);
        self.w.subst.rollback(mark);
        let shown = match print::expr(node) {
            long if long.len() > 40 => "...".to_string(),
            text if matches!(node.kind, ExprKind::Binary(..)) => format!("({text})"),
            text => text,
        };
        fits.then(|| format!("{shown} as {}", self.pretty(want)))
    }

    /// Whether a number or a word written here can be seen not to belong.
    fn refuted(&self, node: &Expr, want: &Ty) -> bool {
        match (&node.kind, &**want) {
            (ExprKind::List(items), Type::List(t)) => items.iter().any(|x| self.refuted(x, t)),
            (ExprKind::Record(items), Type::Record(r)) => items.iter().any(|i| match i {
                RecordItem::Field(n, v) => r.get(n).is_some_and(|f| self.refuted(v, &f.ty)),
                RecordItem::Spread(_) => false,
            }),
            _ => literal_value(node).is_some_and(|v| literal_misfit(&v, want).is_some()),
        }
    }

    /// None when the node is no literal, or the slot takes any value of its
    /// type. Otherwise whatever is wrong with the literal.
    fn literal_reason(&self, node: &Expr, want: &Ty) -> Option<Option<String>> {
        let narrow = matches!(**want, Type::Union(_) | Type::Lit(_) | Type::Refined(_));
        let value = narrow.then(|| literal_value(node))??;
        let bare = matches!(value, Const::Num(n) if n != 0.0) && !self.w.beside && !self.pure;
        if bare && matches!(*widen(want), Type::Quantity(_)) {
            return None;
        }
        Some(literal_misfit(&value, want))
    }

    pub(crate) fn type_at(&self, node: &Expr) -> Ty {
        self.w.out.types.get(&node.id).cloned().unwrap_or_else(var)
    }

    /// The rows of a `Table([...])` written out.
    fn table_rows<'a>(&self, node: &'a Expr) -> Option<&'a [Expr]> {
        let source = self.table_source(node)?;
        if let ExprKind::List(rows) = &source.kind { Some(rows) } else { None }
    }

    fn table_source<'a>(&self, node: &'a Expr) -> Option<&'a Expr> {
        let ExprKind::Call(f, args) = &node.kind else { return None };
        let builtin = matches!(&f.kind, ExprKind::Name(n) if n == "Table") && self.lookup("Table").is_none();
        args.positional.first().filter(|_| builtin)
    }

    /// Whether a node is `Column([...])` written out.
    fn written_column(&self, node: &Expr) -> bool {
        let ExprKind::Call(f, args) = &node.kind else { return false };
        matches!(&f.kind, ExprKind::Name(n) if n == "Column")
            && self.lookup("Column").is_none()
            && matches!(args.positional.as_slice(), [Expr { kind: ExprKind::List(_), .. }])
    }

    pub(crate) fn fits(&mut self, node: &Expr, src: &Ty, dst: &Ty) -> bool {
        let want = self.resolve(dst);
        if let Some(reason) = self.literal_reason(node, &want) {
            return reason.is_none();
        }
        let have = self.resolve(src);
        if self.takes_unit(node, &have, &want) {
            return true;
        }
        let mark = self.w.subst.mark();
        let fits = match (&node.kind, &*want) {
            (_, Type::Opt(inner)) if !matches!(*have, Type::Opt(_) | Type::Missing) => self.fits(node, src, inner),
            (ExprKind::Record(items), Type::Record(r)) => {
                let Type::Record(made) = &*have else { return false };
                // A spread overwrites whatever was written before it.
                let last = items.iter().rposition(|i| matches!(i, RecordItem::Spread(_))).map_or(0, |i| i + 1);
                let written = |name: &str| {
                    items[last..].iter().rev().find_map(|i| match i {
                        RecordItem::Field(n, v) if n == name => Some(v),
                        _ => None,
                    })
                };
                // A field nobody asked for is more likely the one that is
                // absent, spelt wrong.
                let known = made.fields.iter().all(|g| r.get(&g.name).is_some());
                let value = |name: &str| {
                    let default = r.get(name).filter(|_| made.get(name).is_none()).and_then(|f| f.default.as_ref());
                    Self::in_sight(written(name), default)
                };
                let mut filled = Vec::new();
                let fits = r.fields.iter().all(|f| match (written(&f.name), made.get(&f.name)) {
                    (Some(v), Some(g)) => self.fits(v, &g.ty, &alone(r, f)) && self.holds_beside(r, f, &value),
                    (None, Some(g)) => self.w.subst.assignable(&g.ty, &f.ty),
                    _ => match &f.default {
                        Some(d) if known && self.holds_beside(r, f, &value) => {
                            filled.push((f.name.clone(), d.clone()));
                            true
                        }
                        _ => false,
                    },
                });
                if fits && !filled.is_empty() {
                    self.w.out.built.insert(node.id, Built::Filled(filled));
                    self.w.out.types.insert(node.id, want.clone());
                }
                fits
            }
            // A guess at each field is a guess at the record.
            (ExprKind::Record(items), Type::Dist(want_row)) if matches!(*have, Type::Record(_)) => {
                let (Type::Record(made), Type::Record(row)) = (&*have, &*self.resolve(want_row)) else { return false };
                let fits = made.fields.iter().all(|g| row.get(&g.name).is_some())
                    && row.fields.iter().all(|f| {
                        let written = items.iter().rev().find_map(|i| match i {
                            RecordItem::Field(n, v) if **n == *f.name => Some(v),
                            _ => None,
                        });
                        let (Some(v), Some(g)) = (written, made.get(&f.name)) else { return false };
                        self.guesses(v, &g.ty, &f.ty)
                    });
                if fits {
                    self.w.out.built.insert(node.id, Built::Joint);
                    self.w.out.types.insert(node.id, want.clone());
                }
                fits
            }
            (ExprKind::Record(items), Type::Map(key, value)) if matches!(*have, Type::Record(_)) => {
                let Type::Record(made) = &*have else { return false };
                let key = self.resolve(key);
                let fits = made.fields.iter().all(|g| {
                    let named = literal_misfit(&Const::Str(g.name.clone()), &key).is_none();
                    let written = items.iter().rev().find_map(|i| match i {
                        RecordItem::Field(n, v) if **n == *g.name => Some(v),
                        _ => None,
                    });
                    (named || self.w.subst.assignable(&text(), &key))
                        && match written {
                            Some(v) => self.fits(v, &g.ty, value),
                            None => self.w.subst.assignable(&g.ty, value),
                        }
                });
                if fits {
                    self.w.out.built.insert(node.id, Built::Map);
                    self.w.out.types.insert(node.id, want.clone());
                }
                fits
            }
            (ExprKind::Binary(BinOp::Coalesce, _, other), _) if self.w.lenient.contains(&node.id) => {
                let other_type = self.type_at(other);
                self.w.subst.assignable(&have, &algebra::widen_all(&want)) && self.fits(other, &other_type, &want)
            }
            (ExprKind::List(items), Type::List(elem)) if !items.is_empty() => items.iter().all(|item| {
                let have = self.type_at(item);
                self.fits(item, &have, elem)
            }),
            (ExprKind::Tuple(items), Type::Tuple(parts)) if items.len() == parts.len() => {
                items.iter().zip(parts).all(|(item, part)| {
                    let have = self.type_at(item);
                    self.fits(item, &have, part)
                })
            }
            (ExprKind::Call(..), Type::Table(row)) if self.table_source(node).is_some() => {
                // The new table may be changed, and shares the lists in its rows.
                let lending = std::mem::replace(&mut self.w.lending, false);
                let fits = self.fits_table(node, &have, row);
                self.w.lending = lending;
                fits
            }
            (ExprKind::Call(_, args), Type::Col(elem)) if self.written_column(node) => {
                let slot = list(elem.clone());
                let have = self.type_at(&args.positional[0]);
                self.fits(&args.positional[0], &have, &slot)
            }
            // A narrowed name is still what it was declared to be.
            _ => {
                let have = self.given_away(node).unwrap_or(have);
                self.w.subst.assignable(&have, &want)
                    || self.declared(node).is_some_and(|t| self.w.subst.assignable(&t, &want))
                    || self.w.lending && self.w.subst.lends(&have, &want)
            }
        };
        if !fits {
            self.w.subst.rollback(mark);
            return false;
        }
        self.w.slots.insert(node.id, want.clone());
        if self.table_source(node).is_some() {
            // The declared row says what each column holds and in what order.
            self.w.out.types.insert(node.id, want);
        }
        true
    }

    /// Whether a value is a guess at a `want`. A list of guesses is a guess at
    /// a list.
    fn guesses(&mut self, node: &Expr, have: &Ty, want: &Ty) -> bool {
        let want = widen(&self.resolve(want));
        if self.fits(node, have, &Rc::new(Type::Dist(want.clone()))) {
            return true;
        }
        match (&*self.resolve(have), &*want) {
            (Type::List(x), Type::List(y)) => match &node.kind {
                ExprKind::List(items) => items.iter().all(|i| {
                    let have = self.type_at(i);
                    self.guesses(i, &have, y)
                }),
                _ => self.w.subst.assignable(x, &Rc::new(Type::Dist(y.clone()))),
            },
            _ => false,
        }
    }

    /// Zero of anything is zero, so it needs no unit. Any other number needs
    /// its unit in sight.
    fn takes_unit(&self, node: &Expr, have: &Ty, want: &Ty) -> bool {
        // An estimate written as `20 to 40` is two numbers written out.
        if let (Type::Dist(have), Type::Dist(want), ExprKind::Binary(BinOp::To, a, b)) = (&**have, &**want, &node.kind) {
            let unit = matches!(*self.resolve(want), Type::Quantity(_));
            return unit && **have == Type::Num && self.w.beside && written_out(a) && written_out(b);
        }
        if let (Type::Dist(have), Type::Dist(want)) = (&**have, &**want) {
            let unit = matches!(*self.resolve(want), Type::Quantity(_));
            if unit && **have == Type::Num && self.w.beside && self.made_of_numbers(node) {
                return true;
            }
        }
        let want = if let Type::Dist(x) = &**want { self.resolve(x) } else { want.clone() };
        matches!(*want, Type::Quantity(_))
            && **have == Type::Num
            && (literal_value(node) == Some(Const::Num(0.0)) || self.w.beside && written_out(node))
    }

    /// A distribution named with numbers written out, as in `gauss(3, 1)` or
    /// `infer.half_normal(2)`, which reads as those numbers do.
    fn made_of_numbers(&self, node: &Expr) -> bool {
        let args = match &node.kind {
            ExprKind::Call(_, args) => match self.w.out.calls.get(&node.id) {
                Some(Callee::Builtin("gauss" | "uniform")) => args,
                _ => return false,
            },
            ExprKind::Method(obj, _, args) => match &*self.type_at(obj) {
                Type::Module(m) if &*m.name == "std:infer" => args,
                _ => return false,
            },
            _ => return false,
        };
        args.positional.iter().chain(args.named.iter().map(|(_, v)| v)).all(written_out)
    }

    fn fits_table(&mut self, node: &Expr, have: &Ty, row: &Ty) -> bool {
        if let Some(rows) = self.table_rows(node) {
            return rows.iter().all(|item| {
                let have = self.type_at(item);
                self.fits(item, &have, row)
            });
        }
        let (Type::Table(from), Type::Record(want)) = (&**have, &*algebra::open(row)) else {
            return self.w.subst.assignable(have, &Rc::new(Type::Table(row.clone())));
        };
        let source = self.table_source(node);
        let Type::Record(from) = &*algebra::open(from) else {
            return self.w.subst.assignable(have, &Rc::new(Type::Table(row.clone())));
        };
        let columns: &[RecordItem] = match source.map(|s| &s.kind) {
            Some(ExprKind::Record(items)) => items,
            _ => &[],
        };
        want.fields.iter().all(|f| {
            let Some(g) = from.get(&f.name) else { return false };
            let written = columns.iter().rev().find_map(|i| match i {
                RecordItem::Field(n, v) if **n == *f.name && matches!(v.kind, ExprKind::List(_)) => Some(v),
                _ => None,
            });
            match written {
                Some(v) => self.fits(v, &list(g.ty.clone()), &list(f.ty.clone())),
                None => self.w.subst.assignable(&g.ty, &f.ty),
            }
        })
    }

    /// Whether an annotation converts Json by itself, so `let r: Repo =
    /// web.json(url)` needs no `as Repo`. An argument and a return still want
    /// it written, so a conversion cannot fail out of sight inside a call.
    fn converts(&self, src: &Ty, dst: &Ty) -> bool {
        *widen(&self.resolve(src)) == Type::Json && **dst != Type::Json && !contains_param(dst)
    }

    // ── statements ─────────────────────────────────────────────────────

    pub(crate) fn block(&mut self, body: &[Stmt]) {
        self.in_scope(Scope::default(), |c| c.stmts(body));
    }

    pub(crate) fn stmts(&mut self, body: &[Stmt]) {
        let named = |s: &Stmt| match &s.kind {
            StmtKind::Fn(f) => Some((f.sig.name.as_str().into(), s.pos.line)),
            StmtKind::Let { name, .. } => Some((name.as_str().into(), s.pos.line)),
            _ => None,
        };
        self.w.ahead.push(body.iter().filter_map(named).collect());
        let mut declared = 0;
        for (i, stmt) in body.iter().enumerate() {
            if i >= declared {
                declared = i + self.neighbours(&body[i..]).max(1);
            }
            self.stmt(stmt);
        }
        self.w.ahead.pop();
    }

    /// Declares the functions at the head of a block that stand side by side,
    /// so that each can call the others, and says how many there are. Nothing
    /// runs between them, so none can be called before all of them exist.
    fn neighbours(&mut self, body: &[Stmt]) -> usize {
        let fns: Vec<_> =
            body.iter().map_while(|s| if let StmtKind::Fn(f) = &s.kind { Some(f) } else { None }).collect();
        if fns.len() > 1 {
            let out = &self.w.out;
            let said = (out.diags.len(), out.occs.len(), out.holes.len());
            // With no return written, only the body could say what a function
            // gives, and the body may need the others.
            fns.iter().filter(|f| f.sig.ret.is_some()).for_each(|f| self.fn_def(f, false));
            let out = &mut self.w.out;
            out.diags.truncate(said.0);
            out.occs.truncate(said.1);
            out.holes.truncate(said.2);
        }
        fns.len()
    }

    /// Where a name this block has yet to reach is declared.
    pub(crate) fn further_down(&self, name: &str, line: u32) -> Option<u32> {
        let here = self.w.ahead.iter().flatten().filter(|(n, at)| **n == *name && *at > line);
        here.map(|(_, at)| *at).min()
    }

    pub(crate) fn stmt(&mut self, s: &Stmt) {
        let (heard, lapsed) = (self.w.heard.len(), self.w.lapsed.take());
        self.stmt_in(s);
        self.w.heard.truncate(heard);
        self.w.lapsed = lapsed;
    }

    fn stmt_in(&mut self, s: &Stmt) {
        // A derive's doc comments repeat the reader's own, already checked where
        // they were written.
        if let Some(doc) = s.doc.as_ref().filter(|_| self.w.inside.is_none()) {
            self.check_doc(s, &doc.text);
        }
        let Pos { line, col, .. } = s.pos;
        match &s.kind {
            StmtKind::Let { name, ty, value } => self.let_stmt(s, name, ty.as_ref(), value),
            StmtKind::LetPattern { pattern, value } => {
                let t = self.expr(value);
                self.bind_pattern(pattern, &t, false, &[]);
            }
            StmtKind::LetPair { first, second, second_col, value } => {
                self.let_pair(s, first, second, *second_col, value);
            }
            StmtKind::Assign { target, value } => {
                let t = self.expr(value);
                self.assign(target, value, &t);
            }
            StmtKind::Fn(f) => {
                self.unknown_attrs(&s.attrs, "a function");
                self.fn_def(f, true);
            }
            StmtKind::Type { name, tyvars, ty } => {
                self.derivable(&s.attrs, "a type");
                self.type_decl(s, name, tyvars, ty);
            }
            StmtKind::Service(def) => {
                self.derivable(&s.attrs, "a service");
                self.service_def(def, s.pos);
            }
            StmtKind::Layer(def) => {
                self.unknown_attrs(&s.attrs, "a layer");
                self.layer_def(def, s.pos);
            }
            StmtKind::If { cond, then, other } => self.if_stmt(cond, then, other.as_deref()),
            StmtKind::For { target, iter, body } => {
                let seq = self.expr(iter);
                let elem = self.loop_element(s.pos.into(), &seq, false);
                let rows = matches!(*self.resolve(&seq), Type::Table(_));
                let streams = matches!(*self.resolve(&seq), Type::Stream(_));
                let breaks = self.w.breaks;
                self.looped(|c| {
                    if streams {
                        c.next_value(line);
                    }
                    c.in_scope(Scope::default(), |c| {
                        c.bind_pattern(target, &elem, false, &[]);
                        if let (true, PatternKind::Bind(name)) = (rows, &target.kind) {
                            let scope = c.scopes.last_mut().and_then(|s| s.get_mut(name.as_str()));
                            scope.into_iter().for_each(|b| b.row_copy = true);
                        }
                        c.stmts(body);
                    });
                });
                self.w.breaks = breaks;
            }
            StmtKind::While { cond, body } => {
                let breaks = std::mem::replace(&mut self.w.breaks, false);
                self.looped(|c| {
                    c.condition(cond);
                    let (yes, _) = c.narrowing(cond);
                    c.in_scope(yes, |c| c.stmts(body));
                });
                // Only the condition turning false ends a loop with no break.
                if !std::mem::replace(&mut self.w.breaks, breaks) {
                    let (_, no) = self.narrowing(cond);
                    self.scopes.last_mut().expect("the top level never closes").extend(no);
                }
            }
            // The parser has already refused one outside a loop.
            StmtKind::Break => self.w.breaks = true,
            StmtKind::Continue => {}
            StmtKind::Return(value) => self.return_stmt(s, value.as_ref()),
            StmtKind::Yield(value) => self.yield_stmt(s, value),
            StmtKind::Test { name, cases, body } => self.test_def(s, name, cases.as_ref(), body),
            StmtKind::Before(body) => self.hook(s, true, body),
            StmtKind::After(body) => self.hook(s, false, body),
            StmtKind::Assert(e) => {
                self.condition(e);
                let (held, _) = self.narrowing(e);
                self.scopes.last_mut().expect("the top level never closes").extend(held);
            }
            StmtKind::AssertFails(body) => self.block(body),
            StmtKind::Use { path, alias } => self.use_stmt(s, path, alias),
            StmtKind::Module { name, body } => self.derived_module(s.pos, name, body, true),
            StmtKind::NativeType { name } => {
                let ty = Rc::new(Type::Opaque(self.identity(name)));
                self.bind_type(name, vec![], ty, s.pos);
            }
            StmtKind::NativeFn(sig) => {
                let ty = self.signature(sig, "native parameter");
                self.bind(&sig.name, &ty, line, col);
                let needs = match &sig.needs {
                    Some(list) => self.needs_list(list),
                    None => native_needs(&self.key, &sig.name),
                };
                self.set_needs(&sig.name, needs);
                self.writes_nothing(&sig.name);
            }
            StmtKind::Foreign { decls, .. } => decls.iter().for_each(|d| self.foreign(d)),
            StmtKind::Expr(e) => {
                self.expr(e);
            }
        }
    }

    /// Gives a name just declared the services it reaches.
    pub(crate) fn set_needs(&mut self, name: &str, needs: Vec<Name>) {
        let scope = self.scopes.last_mut().expect("the top level never closes");
        if let Some(b) = scope.get_mut(name) {
            b.ty = with_needs(&b.ty, &needs);
            b.needs = needs;
        }
    }

    /// Notes that a name's function is not written in the language, and only
    /// ever writes through a function handed to it.
    pub(crate) fn writes_nothing(&mut self, name: &str) {
        let scope = self.scopes.last_mut().expect("the top level never closes");
        scope.get_mut(name).into_iter().for_each(|b| b.writes = Some(Rc::default()));
    }

    /// A name unique across modules. A program's own names stand alone.
    pub(crate) fn identity(&self, name: &str) -> Name {
        if self.key.is_empty() { name.into() } else { format!("{}::{name}", self.key).into() }
    }

    fn let_stmt(&mut self, s: &Stmt, name: &str, ty: Option<&TypeExpr>, value: &Expr) {
        self.w.quiet = Some(value.id);
        let bound = match ty {
            Some(ann) => {
                let want = self.annotation(ann, s.pos.into());
                let have = self.expect_type(value, Some(&want));
                if self.converts(&have, &want) {
                    self.w.out.coercions.insert(value.id, want.clone());
                } else {
                    self.expect_beside(value, &have, &want, &format!("let {name}"));
                    self.remembers(s.pos.into(), name, value, &want);
                }
                want
            }
            None => {
                let t = self.expr(value);
                self.alias_apart(s.pos.into(), name, value, None);
                t
            }
        };
        // A second name for a function reaches what the function does.
        let (needs, def, writes) = match &value.kind {
            ExprKind::Name(n) => {
                self.lookup(n).map(|b| (b.needs.clone(), b.def, b.writes.clone())).unwrap_or_default()
            }
            ExprKind::Fn(_) => (vec![], Some(self.w.effects.def_at(value.pos.line, value.pos.col)), None),
            _ => match &*self.resolve(&bound) {
                Type::Fn(f) => (f.needs.clone(), None, None),
                _ => (vec![], None, None),
            },
        };
        self.bind(name, &bound, s.pos.line, s.pos.col);
        if matches!(*bound, Type::Dist(_)) {
            self.w.evidence.bindings.insert((s.pos.line, s.pos.col), value.id);
        }
        let scope = self.scopes.last_mut().expect("the top level never closes");
        if let Some(b) = scope.get_mut(name) {
            (b.needs, b.def, b.writes, b.inferred) = (needs, def, writes, ty.is_none());
        }
        // A second name for a narrowed record is proved no longer than the
        // first, since they are one record.
        if let (None, Some(declared), Type::Record(_)) = (ty, self.declared(value), &*self.resolve(&bound)) {
            self.proves(name);
            let scope = self.scopes.last_mut().expect("the top level never closes");
            scope.get_mut(name).into_iter().for_each(|b| b.declared = Some(declared.clone()));
        }
    }

    /// `let value, issues = raw as T`. Taking the issues is what stops a failed
    /// conversion from ending the program.
    fn let_pair(&mut self, s: &Stmt, first: &str, second: &str, second_col: u32, value: &Expr) {
        let ExprKind::As { expr, ty, .. } = &value.kind else { return };
        self.expr(expr);
        let t = self.annotation(ty, value.into());
        self.w.out.targets.insert(value.id, t.clone());
        // Of a list, the rows that fit, in order.
        let kept = if matches!(*algebra::open(&t), Type::List(_) | Type::Table(_) | Type::Opt(_)) { t } else { algebra::opt(t) };
        self.w.out.types.insert(value.id, kept.clone());
        self.bind(first, &kept, s.pos.line, s.pos.col);
        let issue = algebra::record(vec![("path".into(), text()), ("message".into(), text())]);
        self.bind(second, &list(issue), s.pos.line, second_col);
    }

    fn type_decl(&mut self, s: &Stmt, name: &str, tyvars: &[String], ty: &TypeExpr) {
        let vars: Vec<Name> = tyvars.iter().map(|v| v.as_str().into()).collect();
        let types = vars.iter().map(|v| (v.clone(), Rc::new(Type::Param(v.clone(), false)))).collect();
        self.w.tyvars.push(TyScope { types, ..Default::default() });
        let mut t = self.annotation(ty, s.pos.into());
        self.w.tyvars.pop();
        if let Some(tie) = self.ties.get(name).filter(|_| self.w.inside.is_none()) {
            let knot = tie.knot.clone();
            match tie.fault.clone() {
                Some((message, hint)) => {
                    self.error_try(s.pos, message, hint);
                }
                None => knot.tie(t),
            }
            t = tied(&knot);
        }
        self.bind_type(name, vars, t, s.pos);
    }

    fn use_stmt(&mut self, s: &Stmt, spec: &str, alias: &str) {
        let module = match self.loader.load(spec, &self.key, self.path.as_deref()) {
            Ok(m) => m,
            Err(e) => {
                if !self.w.broken.iter().any(|(path, _)| path == spec) {
                    self.report(s.pos.into(), e.error.message, e.error.hint);
                    if let Some(d) = self.w.out.diags.last_mut() {
                        d.cycle = e.cycle;
                    }
                }
                // The name still stands for something, so that what the file
                // does with it is not a second mistake.
                self.w.broken.push((spec.into(), alias.into()));
                self.bind(alias, &var(), s.pos.line, s.pos.col);
                return;
            }
        };
        self.w.out.uses.insert(spec.into(), module.key.clone());
        let values = module.values.iter().map(|(n, b)| (n.clone(), b.ty.clone())).collect();
        let ty = Rc::new(Type::Module(Rc::new(ModuleType { name: module.key.clone(), values })));
        self.bind(alias, &ty, s.pos.line, s.pos.col);
        // A module's types live under their dotted name, `sqlite.Db`.
        let site = span_of(s.pos.line, s.pos.col, alias);
        for (name, tyvars, ty) in &module.types {
            let name = format!("{alias}.{name}").into();
            self.types.set(TypeDef { name, tyvars: tyvars.clone(), ty: ty.clone(), site });
        }
        for d in &module.defaults {
            if !self.defaults.iter().any(|(n, _)| *n == d.0) {
                self.defaults.push(d.clone());
            }
        }
        for (id, values) in &module.derived {
            if !self.derived.iter().any(|d| d.id == *id) {
                self.derived.push(Derived { id: id.clone(), scope: values.iter().cloned().collect() });
            }
        }
        self.modules.retain(|(n, _)| **n != *alias);
        self.modules.push((alias.into(), module));
    }

    fn hook(&mut self, s: &Stmt, before: bool, body: &[Stmt]) {
        if !self.w.tests.is_empty() {
            let word = if before { "before" } else { "after" };
            self.error_try(
                s.pos,
                format!("'{word}' must come before the tests it wraps"),
                "move it above the first test in the file",
            );
        }
        self.w.hooks.push((before, body.to_vec()));
    }

    fn test_def(&mut self, s: &Stmt, name: &str, cases: Option<&(Pattern, Expr)>, body: &[Stmt]) {
        if !self.w.tests.insert(name.into()) {
            self.error(s.pos, format!("duplicate test name '{name}'"));
        }
        self.later(s.pos.into(), |c| c.test_body(s, cases, body));
    }

    fn test_body(&mut self, s: &Stmt, cases: Option<&(Pattern, Expr)>, body: &[Stmt]) {
        self.in_scope(Scope::default(), |c| {
            if let Some((target, cases)) = cases {
                let seq = c.expr(cases);
                let elem = c.loop_element(s.pos.into(), &seq, true);
                c.bind_pattern(target, &elem, false, &[]);
            }
            // The hooks share the test's scope, so what the setup declares is
            // there for the body and the teardown.
            let hooks = std::mem::take(&mut c.w.hooks);
            hooks.iter().filter(|(before, _)| *before).for_each(|(_, b)| c.stmts(b));
            c.stmts(body);
            hooks.iter().filter(|(before, _)| !*before).for_each(|(_, b)| c.stmts(b));
            c.w.hooks = hooks;
        });
    }

    fn yield_stmt(&mut self, s: &Stmt, value: &Expr) {
        let (want, blocked) = (self.frame().yields.clone(), self.frame().blocked.last().copied());
        if let Some(inside) = blocked {
            self.expr(value);
            self.error(s.pos, format!("yield inside {inside} cannot suspend, use if"));
            return;
        }
        let Some(want) = want else {
            self.expr(value);
            self.error_try(
                s.pos,
                "yield outside a function makes no stream",
                "fn firsts(xs: str[]) { for x in xs { yield x[0] } }",
            );
            return;
        };
        let have = self.expect_type(value, Some(&want));
        self.expect(value, &have, &want, "yield");
    }

    fn return_stmt(&mut self, s: &Stmt, value: Option<&Expr>) {
        let Some(want) = self.frame().ret.clone() else {
            self.error(s.pos, "return outside a function");
            return;
        };
        if self.frame().yields.is_some() {
            if value.is_some() {
                self.error(s.pos, "a generator ends with a bare return; yield its values instead");
            }
            return;
        }
        let (have, fits) = match value {
            Some(v) => {
                let have = self.expect_type(v, Some(&want));
                let fits = self.fits(v, &have, &want);
                (have, fits)
            }
            None => (nil(), self.w.subst.assignable(&nil(), &want)),
        };
        if !fits {
            let hint = self.absent_hint(&have, &want).or_else(|| self.claim_hint(value?, &have, &want));
            let (want, have) = (self.pretty(&want), self.pretty(&have));
            self.report(s.pos.into(), format!("return type mismatch, this function returns {want}, got {have}"), hint);
        }
    }

    /// The element type of what a `for` or a test's cases go over. A test can
    /// also draw its cases from a distribution.
    fn loop_element(&mut self, at: Span, seq: &Ty, test: bool) -> Ty {
        let t = widen(&self.resolve(seq));
        match &*t {
            Type::List(x) | Type::Stream(x) | Type::Set(x) | Type::Table(x) | Type::Col(x) | Type::Map(x, _) => x.clone(),
            Type::Dist(x) if test => x.clone(),
            Type::Str => t,
            Type::Var(_) => var(),
            _ => {
                let shown = self.pretty(&t);
                let message = format!("cannot loop over {shown}");
                match &*t {
                    Type::Record(_) => self.error_try(at, message, "let m: Map[str, num] = {a: 1}, then for (k, v) in m.items()"),
                    Type::Num => self.error_try(at, message, "for i in range(n)"),
                    _ => self.error(at, message),
                }
            }
        }
    }

    // ── functions ──────────────────────────────────────────────────────

    /// Declares a function and checks its body, or only declares it.
    fn fn_def(&mut self, f: &FnDef, with_body: bool) {
        let sig = &f.sig;
        let def = self.w.effects.enter(&self.path_name(&sig.name), sig.pos.line, sig.pos.col);
        if let Some(list) = &sig.needs {
            let needs = self.needs_list(list);
            let at = self.place(span_of(sig.pos.line, sig.pos.col, &sig.name));
            self.w.effects.declare(def, needs, at);
        }
        let head = Head {
            at: sig.pos.into(),
            name: Some(&sig.name),
            what: format!("'{}'", sig.name),
            tyvars: Some(&sig.tyvars),
            params: &sig.params,
            ret: sig.ret.as_ref(),
            expected: None,
            def,
        };
        self.fn_body(head, &f.body, with_body);
    }

    /// Types a function's parameters, body and return. A named one is declared
    /// before its body is checked, so it can call itself.
    pub(crate) fn fn_body(&mut self, h: Head, body: &[Stmt], with_body: bool) -> Ty {
        self.push_tyvars(h.tyvars);
        let params: Vec<Ty> = h.params.iter().enumerate().map(|(i, p)| self.param_type(&h, i, p)).collect();
        let meta = self.param_meta(h.params, &params);
        let wanted_ret = h.expected.as_ref().filter(|_| h.name.is_some()).map(|f| f.ret.clone());
        let mut ret = match h.ret {
            Some(t) => self.annotation(t, h.at),
            None => wanted_ret.unwrap_or_else(var),
        };
        let mut yields = None;
        if has_yield(body) {
            let elem = match (&*self.resolve(&ret), h.ret) {
                (Type::Stream(x), _) => x.clone(),
                (_, None) => var(),
                _ => {
                    let shown = self.pretty(&ret);
                    self.error_try(
                        h.at,
                        format!("a generator returns Stream[T], not {shown}"),
                        "fn firsts(xs: str[]) -> Stream[str] { ... yield x }",
                    )
                }
            };
            ret = stream(elem.clone());
            yields = Some(elem);
        }
        let (tyvars, [ordered, written, nums, numeric]) = h.tyvars.map(tyvar_names).unwrap_or_default();
        let ty = FnType { params: params.clone(), ret: ret.clone(), tyvars, ordered, written, nums, numeric, meta, needs: vec![] };
        let ty = Rc::new(Type::Fn(ty));
        if let Some(name) = h.name {
            self.bind(name, &ty, h.at.line, h.at.col);
            let scope = self.scopes.last_mut().expect("the top level never closes");
            scope.get_mut(name).into_iter().for_each(|b| b.def = Some(h.def));
        }
        if with_body {
            let generator = yields.is_some();
            let depth = self.scopes.len();
            let frame = Frame { ret: Some(ret.clone()), yields, def: h.def, provided: vec![], blocked: vec![], depth };
            self.w.frames.push(frame);
            if generator {
                self.w.effects.waits(h.def);
            }
            self.later(h.at, |c| {
                c.in_scope(Scope::default(), |c| {
                    c.bind_params(h.params, &params);
                    c.lend_params(h.params, h.def);
                    c.stmts(body);
                });
            });
            self.w.frames.pop();
            let settled = self.resolve(&ret);
            if !generator && !matches!(*settled, Type::Var(_) | Type::Nil) && !self.leaves(body) {
                let whose = h.name.map(|n| format!(" '{n}'")).unwrap_or_default();
                let shown = self.pretty(&settled);
                self.error(h.at, format!("function{whose} can finish without returning {shown}"));
            }
            // Nothing was returned, so nothing is what it returns.
            if let Type::Var(id) = &*ret {
                if !self.w.subst.is_bound(*id) {
                    self.w.subst.bind(*id, nil());
                }
            }
        }
        self.w.tyvars.pop();
        ty
    }

    fn param_type(&mut self, h: &Head, i: usize, p: &Param) -> Ty {
        if let Some(t) = &p.ty {
            return self.annotation(t, h.at);
        }
        // What the function is passed to can say what it will be given.
        let wanted = h.expected.as_ref().and_then(|f| f.params.get(i)).map(|t| self.resolve(t));
        if let Some(t) = wanted.filter(|t| !matches!(**t, Type::Var(_))) {
            return t;
        }
        let hint = match h.name {
            Some(n) => format!("fn {n}({}: num, ...)", p.name),
            None => "fn(x: num) { return x * 2 }".into(),
        };
        self.error_try(h.at, format!("parameter '{}' of {} needs a type annotation", p.name, h.what), hint)
    }

    /// Parameter names and how many a call must give. A default is checked
    /// here, in the scope that declares the function.
    pub(crate) fn param_meta(&mut self, params: &[Param], types: &[Ty]) -> FnMeta {
        let mut required = None;
        for (i, p) in params.iter().enumerate() {
            let Some(default) = &p.default else { continue };
            required.get_or_insert(i);
            let have = self.expect_type(default, Some(&types[i]));
            self.expect_beside(default, &have, &types[i], &format!("the default for '{}'", p.name));
        }
        FnMeta { names: params.iter().map(|p| p.name.as_str().into()).collect(), required }
    }

    pub(crate) fn bind_params(&mut self, params: &[Param], types: &[Ty]) {
        for (p, t) in params.iter().zip(types) {
            match &p.pattern {
                Some(pattern) => self.bind_pattern(pattern, t, false, &[]),
                None => self.bind(&p.name, t, p.pos.line, p.pos.col),
            }
        }
    }

    /// Marks the parameters that hold a function as the caller's to answer for.
    fn lend_params(&mut self, params: &[Param], def: DefId) {
        let scope = self.scopes.last_mut().expect("the top level never closes");
        for p in params {
            scope.get_mut(p.name.as_str()).into_iter().for_each(|b| b.param = Some(def));
        }
    }

    /// The type of a function with no body to read.
    pub(crate) fn signature(&mut self, sig: &Signature, what: &str) -> Ty {
        self.push_tyvars(Some(&sig.tyvars));
        let mut params = Vec::new();
        for p in &sig.params {
            params.push(match &p.ty {
                Some(t) => self.annotation(t, sig.pos.into()),
                None => self.error(sig.pos, format!("{what} '{}' needs a type", p.name)),
            });
        }
        let meta = self.param_meta(&sig.params, &params);
        let ret = sig.ret.as_ref().map_or_else(nil, |t| self.annotation(t, sig.pos.into()));
        self.w.tyvars.pop();
        let (tyvars, [ordered, written, nums, numeric]) = tyvar_names(&sig.tyvars);
        Rc::new(Type::Fn(FnType { params, ret, tyvars, ordered, written, nums, numeric, meta, needs: vec![] }))
    }

    fn push_tyvars(&mut self, tyvars: Option<&TyVars>) {
        let (names, [ordered, written, nums, numeric]) = tyvars.map(tyvar_names).unwrap_or_default();
        let param = |v: Name| {
            let bounded = ordered.contains(&v);
            (v.clone(), Rc::new(Type::Param(v, bounded)))
        };
        self.w.tyvars.push(TyScope { types: names.into_iter().map(param).collect(), written, nums, numeric });
    }

    // ── flow ───────────────────────────────────────────────────────────

    /// Whether a block always departs by its last statement. `fail` counts,
    /// because it never comes back.
    pub(crate) fn leaves(&self, block: &[Stmt]) -> bool {
        let Some(last) = block.last() else { return false };
        match &last.kind {
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
            StmtKind::If { then, other, .. } => other.as_ref().is_some_and(|o| self.leaves(then) && self.leaves(o)),
            StmtKind::Expr(e) => match &e.kind {
                ExprKind::Call(f, _) => {
                    matches!(&f.kind, ExprKind::Name(n) if n == "fail") && self.lookup("fail").is_none()
                }
                ExprKind::Match(_, arms) => arms
                    .iter()
                    .all(|a| a.guard.is_none() && matches!(&a.body, ArmBody::Block(b) if self.leaves(b))),
                ExprKind::Provide(_, body) => self.leaves(body),
                _ => false,
            },
            _ => false,
        }
    }

    fn if_stmt(&mut self, cond: &Expr, then: &[Stmt], other: Option<&[Stmt]>) {
        self.condition(cond);
        let (yes, no) = self.narrowing(cond);
        let (then_end, then_lost) = self.branch(yes, then);
        let (other_end, other_lost) = match other {
            Some(other) => self.branch(no, other),
            None => (no, vec![]),
        };
        // A branch that always departs takes what it proved with it, so what
        // comes after runs under the other one. With both there, only what they
        // agree on holds.
        let (then_leaves, other_leaves) = (self.leaves(then), other.is_some_and(|o| self.leaves(o)));
        if !then_leaves {
            self.lose(then_lost);
        }
        if !other_leaves {
            self.lose(other_lost);
        }
        let known = match (then_leaves, other_leaves) {
            (true, false) => other_end,
            (false, true) => then_end,
            (true, true) => Scope::default(),
            (false, false) => {
                let same = |(n, b): &(Name, Binding)| other_end.get(n).is_some_and(|o| o.ty == b.ty);
                then_end.into_iter().filter(same).collect()
            }
        };
        self.scopes.last_mut().expect("the top level never closes").extend(known);
    }

    pub(crate) fn condition(&mut self, node: &Expr) {
        if matches!(node.kind, ExprKind::Hole) {
            self.expect_type(node, Some(&algebra::boolean()));
            return;
        }
        let t = self.expr(node);
        self.check_condition(node.into(), &t);
    }

    pub(crate) fn check_condition(&mut self, at: Span, t: &Ty) {
        let t = widen(&self.resolve(t));
        let shown = self.pretty(&t);
        match &*t {
            Type::Bool | Type::Var(_) => {}
            Type::Dist(_) => {
                let message = format!("branching on a distribution ({shown}) without a confidence level");
                self.error_try(at, message, EVIDENCE_HINT);
            }
            Type::Col(x) if **x == Type::Bool => {
                self.error_try(
                    at,
                    "a column of bools is many answers, and a condition wants one",
                    "(t.x > 0).all() or (t.x > 0).any()",
                );
            }
            Type::Opaque(n) if matches!(&**n, "Region" | "Clip") => {
                self.error_try(at, "branching on perceptual evidence without a confidence level", "if r @ 0.8 { }");
            }
            _ => {
                self.error(at, format!("condition must be a bool, got {shown}"));
            }
        }
    }

    pub(crate) fn match_expr(&mut self, node: &Expr, subject: &Expr, arms: &[Arm], expected: Option<&Ty>) -> Ty {
        let st = self.expr(subject);
        let st = self.resolve(&st);
        match &*widen(&st) {
            Type::Dist(_) => {
                let shown = self.pretty(&st);
                return self.error_try(
                    node,
                    format!("match on a distribution ({shown}) needs a confidence level first"),
                    "match (d > 3) @ 0.9 { true => ... }",
                );
            }
            Type::Opaque(n) if matches!(&**n, "Region" | "Clip") => {
                return self.error_try(
                    node,
                    "match on perceptual evidence needs a confidence level first",
                    "match r @ 0.8 { true => ... }",
                );
            }
            _ => {}
        }
        self.frame().blocked.push("a match arm");
        let mut types = Vec::new();
        let mut narrowed: Vec<String> = Vec::new();
        let mut missing_taken = false;
        let mut patterns_ok = true;
        let mut lost = Vec::new();
        for arm in arms {
            let mut subject = self.resolve(&st);
            if let (true, Type::Opt(inner)) = (missing_taken, &*subject.clone()) {
                subject = inner.clone();
            }
            let before = self.w.out.diags.len();
            let (t, gone) = self.apart(|c| c.arm_type(arm, &subject, &narrowed, expected));
            types.push(t);
            lost.extend(gone);
            patterns_ok &= self.w.out.diags.len() == before;
            // A guarded arm may decline the value, so it narrows nothing.
            if arm.guard.is_none() {
                missing_taken |= arm.pattern.kind == PatternKind::Missing;
                if let PatternKind::Record(fields, _) = &arm.pattern.kind {
                    let taken = fields.iter().filter(|(_, p)| p.kind == PatternKind::Missing);
                    narrowed.extend(taken.map(|(n, _)| n.clone()));
                }
            }
        }
        self.lose(lost);
        self.frame().blocked.pop();
        let result = self.arms_agree(arms, &types);
        if patterns_ok && !matches!(*self.resolve(&st), Type::Var(_)) {
            let (witness, unreachable) = check_match(&st, arms, &self.w.subst);
            if let Some(w) = witness {
                let message =
                    if w == "_" { "match does not cover every case".into() } else { format!("match does not cover {w}") };
                self.error_try(node, message, "add an arm, or end with _ => ...");
            }
            for i in unreachable {
                self.error(arms[i].pos, "this arm is unreachable, earlier arms cover it");
            }
        }
        self.resolve(&result)
    }

    fn arm_type(&mut self, arm: &Arm, subject: &Ty, narrowed: &[String], expected: Option<&Ty>) -> Ty {
        self.in_scope(Scope::default(), |c| {
            c.bind_pattern(&arm.pattern, subject, true, narrowed);
            if let Some(guard) = &arm.guard {
                c.condition(guard);
            }
            let t = match &arm.body {
                ArmBody::Expr(e) => c.expect_type(e, expected),
                ArmBody::Block(b) => c.block_value(b, expected),
            };
            c.resolve(&t)
        })
    }

    /// The type of a block's trailing expression, or nil without one.
    pub(crate) fn block_value(&mut self, body: &[Stmt], expected: Option<&Ty>) -> Ty {
        let Some((last, rest)) = body.split_last() else { return nil() };
        self.stmts(rest);
        if let StmtKind::Expr(e) = &last.kind {
            return self.expect_type(e, expected);
        }
        self.stmt(last);
        // A block that always leaves never gives a value back.
        nil()
    }

    fn arms_agree(&mut self, arms: &[Arm], types: &[Ty]) -> Ty {
        // One nil arm makes the match a statement, and its values are dropped.
        if types.iter().any(|t| **t == Type::Nil) {
            return nil();
        }
        let result = var();
        for (arm, t) in arms.iter().zip(types) {
            if !self.w.subst.agree(t, &result) {
                let (a, b) = (self.pretty(&result), self.pretty(t));
                self.error(arm.pos, format!("match arms disagree: {a} and {b}"));
            }
        }
        result
    }

    pub(crate) fn hole(&mut self, node: &Expr, expected: Option<&Ty>) -> Ty {
        let required = expected.cloned().unwrap_or_else(var);
        let mut scope = Vec::new();
        for s in &self.scopes {
            let mut names: Vec<_> = s.iter().map(|(n, b)| (n.clone(), b.ty.clone())).collect();
            names.sort_by(|a, b| a.0.cmp(&b.0));
            scope.extend(names);
        }
        self.w.out.holes.push(HoleFact { id: node.id, pos: node.pos, required: required.clone(), scope });
        required
    }

    pub(crate) fn callee(&mut self, node: &Expr, callee: Callee) {
        self.w.out.calls.insert(node.id, callee);
    }
}

/// The type a knot's own declaration means, at its own parameters.
fn tied(knot: &Rc<Knot>) -> Ty {
    let args = knot.vars.iter().map(|v| Rc::new(Type::Param(v.clone(), false))).collect();
    Rc::new(Type::Rec(knot.clone(), args))
}

/// The part of a function that is not its body.
pub(crate) struct Head<'a> {
    pub at: Span,
    /// None for one written as a value.
    pub name: Option<&'a str>,
    /// How a message names it.
    pub what: String,
    pub tyvars: Option<&'a TyVars>,
    pub params: &'a [Param],
    pub ret: Option<&'a TypeExpr>,
    /// The type of the slot it is written into.
    pub expected: Option<FnType>,
    pub def: DefId,
}

/// A declaration's type parameters, then the ones bounded `ord`, `lit`,
/// `nums` and `numeric`.
pub(crate) fn tyvar_names(t: &TyVars) -> (Vec<Name>, [Vec<Name>; 4]) {
    let bounded = |bound: &str| t.bounds.iter().filter(|(_, b)| b == bound).map(|(n, _)| n.as_str().into()).collect();
    (t.names.iter().map(|n| n.as_str().into()).collect(), ["ord", "lit", "nums", "numeric"].map(bounded))
}

/// The same type, saying what calling it reaches.
fn with_needs(t: &Ty, needs: &[Name]) -> Ty {
    match &**t {
        Type::Fn(f) if f.needs != needs => Rc::new(Type::Fn(FnType { needs: needs.to_vec(), ..f.clone() })),
        _ => t.clone(),
    }
}

/// `sys` binds the operating system, so its declarations reach it even where
/// they do not say so.
fn native_needs(key: &str, name: &str) -> Vec<Name> {
    let stem = key.rsplit([':', '/']).next().unwrap_or(key);
    if stem.trim_end_matches(".mt") != "sys" {
        return vec![];
    }
    let service = match name {
        "env" | "cwd" | "sh" | "args" => "Proc",
        "write" | "exists" | "mkdir" | "move" | "copy" => "Fs",
        "random" => "Random",
        _ => return vec![],
    };
    vec![service.into()]
}

/// Whether an expression is numbers and arithmetic on them, `180 / 3.14`.
fn written_out(e: &Expr) -> bool {
    use BinOp::*;
    match &e.kind {
        ExprKind::Num(_) => true,
        ExprKind::Unary(UnOp::Neg, x) => written_out(x),
        ExprKind::Binary(Add | Sub | Mul | Div | Rem | Pow, a, b) => written_out(a) && written_out(b),
        _ => false,
    }
}

pub(crate) fn literal_value(e: &Expr) -> Option<Const> {
    Some(match &e.kind {
        ExprKind::Num(n) => Const::Num(*n),
        ExprKind::Dur(n) => Const::Dur(*n),
        ExprKind::Str(s) => Const::Str(s.as_str().into()),
        ExprKind::Bool(b) => Const::Bool(*b),
        ExprKind::Unary(UnOp::Neg, x) => match x.kind {
            ExprKind::Num(n) => Const::Num(-n),
            _ => return None,
        },
        _ => return None,
    })
}

pub(crate) fn span_of(line: u32, col: u32, name: &str) -> Span {
    Span { line, col, end: col + name.chars().count() as u32 }
}

impl From<Pos> for Span {
    fn from(p: Pos) -> Self {
        Span { line: p.line, col: p.col, end: p.col + 1 }
    }
}

impl From<&Expr> for Span {
    fn from(e: &Expr) -> Self {
        match &e.kind {
            ExprKind::Name(n) => span_of(e.pos.line, e.pos.col, n),
            _ => e.pos.into(),
        }
    }
}

impl From<&Pattern> for Span {
    fn from(p: &Pattern) -> Self {
        p.pos.into()
    }
}
