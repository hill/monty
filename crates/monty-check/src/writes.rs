//! What running a function can write, and what that does to a proof.
//!
//! A record is shared by everything that holds it, so a call can put `missing`
//! where a test has just found a value. Checking a body notes the fields and
//! the outside names it assigns, and the answer for a whole function comes from
//! the graph afterwards, since it may call one declared below it. So a file is
//! checked once on the guess that no call writes anything, and again with the
//! answer when that guess kept a proof alive that a call would have ended.

use crate::algebra::{any_inner, open, widen};
use crate::checker::{Binding, Checker};
use crate::effects::{DefId, Span, TOP};
use crate::narrow::access_path;
use crate::print;
use crate::types::*;
use crate::Callee;
use monty_syntax::ast::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

/// A variable, by its name and where it is declared.
pub(crate) type Site = (Name, u32, u32);

/// What running something can write. Each write says whether the value may be
/// missing, because one that is there leaves a proof of that standing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Writes {
    pub(crate) fields: FxHashMap<Name, bool>,
    /// Variables from outside the function.
    pub(crate) vars: FxHashMap<Site, bool>,
    /// Calls a function value nobody can see, which may write anything.
    pub(crate) unknown: bool,
    /// Functions whose parameters it calls. Whoever calls those functions
    /// passes the value, and answers for it there.
    pub(crate) lent: FxHashSet<DefId>,
    /// Takes values from a stream, which runs the generator behind it.
    pub(crate) streams: bool,
    /// Calls an operation that a layer in some other file may answer, which can
    /// write any field that file can reach. The file that has the layer in
    /// sight works out what it writes for itself.
    pub(crate) asks: bool,
}

fn note<K: std::hash::Hash + Eq>(into: &mut FxHashMap<K, bool>, key: K, absent: bool) -> bool {
    match into.entry(key) {
        std::collections::hash_map::Entry::Occupied(mut e) => {
            let grew = absent && !*e.get();
            *e.get_mut() |= absent;
            grew
        }
        std::collections::hash_map::Entry::Vacant(e) => {
            e.insert(absent);
            true
        }
    }
}

impl Writes {
    pub(crate) fn field(name: &str, absent: bool) -> Self {
        Writes { fields: FxHashMap::from_iter([(name.into(), absent)]), ..Default::default() }
    }

    /// Adds what `from` writes, and says whether any of it was new.
    pub(crate) fn merge(&mut self, from: &Writes) -> bool {
        let mut grew = from.unknown && !self.unknown || from.streams && !self.streams || from.asks && !self.asks;
        self.unknown |= from.unknown;
        self.asks |= from.asks;
        self.streams |= from.streams;
        from.fields.iter().for_each(|(n, a)| grew |= note(&mut self.fields, n.clone(), *a));
        from.vars.iter().for_each(|(s, a)| grew |= note(&mut self.vars, s.clone(), *a));
        from.lent.iter().for_each(|d| grew |= self.lent.insert(*d));
        grew
    }

    /// The same for a call made inside `caller`, whose own parameters are the
    /// business of whoever calls it.
    pub(crate) fn merge_call(&mut self, from: &Writes, caller: DefId) -> bool {
        if from.lent.contains(&caller) {
            let mut from = from.clone();
            from.lent.remove(&caller);
            return self.merge(&from);
        }
        self.merge(from)
    }

    fn to_field(&self, name: &str) -> Option<bool> {
        if self.unknown || self.asks || !self.lent.is_empty() { Some(true) } else { self.fields.get(name).copied() }
    }
}

/// Something that ran.
#[derive(Debug, Clone)]
pub(crate) enum Ran {
    Def(DefId),
    /// A function from another module.
    Known(Rc<Writes>),
    /// An operation, answered by whichever layer is around it.
    Service(Name),
    /// The same, where the layer may be in a file that is out of sight.
    Asks,
    Stream,
    Unknown,
    /// Anything in the file, for a function that can run at any later time.
    Later,
}

/// What a walk found out about every function in the file.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub defs: Vec<Writes>,
    services: FxHashMap<Name, Writes>,
    streams: Writes,
    /// Every variable some function assigns from outside it.
    captured: Writes,
    /// Every write in the file.
    anywhere: Writes,
}

impl Facts {
    fn of(&self, ran: &[Ran]) -> Writes {
        let mut out = Writes::default();
        for r in ran {
            match r {
                Ran::Def(d) => {
                    self.defs.get(*d).map(|w| out.merge(w));
                }
                Ran::Known(w) => {
                    out.merge(w);
                }
                Ran::Service(s) => {
                    self.services.get(s).map(|w| out.merge(w));
                }
                Ran::Asks => out.asks = true,
                Ran::Stream => out.streams = true,
                Ran::Unknown => out.unknown = true,
                Ran::Later => {
                    out.merge(&self.anywhere);
                }
            }
        }
        if out.streams {
            out.merge(&self.streams);
        }
        if out.unknown || out.asks || !out.lent.is_empty() {
            out.merge(&self.captured);
        }
        out
    }
}

/// A proof that has ended, and why.
pub(crate) struct Ended {
    site: Site,
    fields: Vec<Name>,
    why: String,
}

/// Whether a value of this type is a function, or holds one.
fn holds_fn(t: &Ty, within: &mut Vec<Ty>) -> bool {
    match &**t {
        Type::Fn(_) => true,
        Type::Rec(..) => {
            if within.contains(t) {
                return false;
            }
            within.push(t.clone());
            holds_fn(&open(t), within)
        }
        _ => any_inner(t, &mut |x| holds_fn(x, within)),
    }
}

impl Checker {
    fn site(name: &str, b: &Binding) -> Site {
        (name.into(), b.line, b.col)
    }

    fn may_be_missing(&self, t: &Ty) -> bool {
        matches!(*self.resolve(t), Type::Opt(_) | Type::Missing | Type::Var(_) | Type::Param(..))
    }

    // ── what runs ──────────────────────────────────────────────────────

    /// Notes that evaluating this expression may run what a name holds.
    pub(crate) fn may_run(&mut self, b: &Binding) {
        match (b.def, &b.writes) {
            (Some(def), _) => self.w.heard.push(Ran::Def(def)),
            (None, Some(writes)) => self.runs_known(&writes.clone()),
            _ => {}
        }
    }

    /// Notes a call to an operation. A function may be called where a layer
    /// answers that this file cannot see, if the file is a module or an entry
    /// of a session. What runs at the top level has its layers in sight.
    pub(crate) fn runs_service(&mut self, service: &str) {
        self.w.heard.push(Ran::Service(service.into()));
        let abroad = self.session || !self.key.is_empty();
        let frame = self.frame();
        let (def, answered) = (frame.def, frame.provided.iter().any(|p| **p == *service));
        if abroad && def != TOP && !answered {
            self.w.effects.writes(def).asks = true;
            self.w.heard.push(Ran::Asks);
        }
    }

    pub(crate) fn runs_known(&mut self, writes: &Rc<Writes>) {
        let def = self.frame().def;
        self.w.effects.writes(def).merge(writes);
        self.w.heard.push(Ran::Known(writes.clone()));
    }

    /// Whether what a function value does is already charged where it is
    /// mentioned.
    fn seen(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Fn(_) => true,
            ExprKind::Name(n) => self.lookup(n).is_none_or(|b| b.def.is_some() || b.writes.is_some()),
            ExprKind::Attr(x, _) if matches!(*self.resolve(&self.type_at(x)), Type::Module(_) | Type::Service(_)) => true,
            ExprKind::List(items) | ExprKind::Tuple(items) => items.iter().all(|i| self.settled(i)),
            ExprKind::Record(items) => items.iter().all(|i| match i {
                RecordItem::Field(_, v) | RecordItem::Spread(v) => self.settled(v),
            }),
            ExprKind::If { then, other, .. } => self.settled(then) && self.settled(other),
            _ => false,
        }
    }

    /// The same, for a value that may hold no function at all.
    fn settled(&self, e: &Expr) -> bool {
        !holds_fn(&self.resolve(&self.type_at(e)), &mut vec![]) || self.seen(e)
    }

    /// Notes a call to a function value that could be anything.
    fn runs_unseen(&mut self, e: &Expr) {
        let mut root = e;
        while let ExprKind::Attr(x, _) | ExprKind::Index(x, _) = &root.kind {
            root = x;
        }
        let owner = if let ExprKind::Name(n) = &root.kind { self.lookup(n).and_then(|b| b.param) } else { None };
        let def = self.frame().def;
        match owner {
            Some(owner) if owner == def => {}
            Some(owner) => {
                self.w.effects.writes(def).lent.insert(owner);
            }
            None => self.w.effects.writes(def).unknown = true,
        }
        self.w.heard.push(Ran::Unknown);
    }

    /// Settles what a finished call did to the proofs around it. `from` is
    /// where in `heard` the call began.
    pub(crate) fn ran(&mut self, node: &Expr, from: usize) {
        let (target, args) = match &node.kind {
            ExprKind::Call(f, args) => (&**f, args),
            ExprKind::Method(obj, _, args) => (&**obj, args),
            _ => return,
        };
        let callee = self.w.out.calls.get(&node.id).cloned();
        let of = self.resolve(&widen(&self.resolve(&self.type_at(target))));
        let is_method = matches!(node.kind, ExprKind::Method(..));
        // The language's own functions run a function handed to them and never
        // one they find inside a value.
        let own = matches!(callee, Some(Callee::Builtin(_) | Callee::Method(_)));
        let held = is_method && !matches!(callee, Some(Callee::Function { .. })) && matches!(*of, Type::Record(_));
        if held || !is_method && !own && !self.seen(target) {
            self.runs_unseen(target);
        }
        let given: Vec<&Expr> = args.positional.iter().chain(args.named.iter().map(|(_, v)| v)).collect();
        for a in &given {
            let direct = matches!(*self.resolve(&self.type_at(a)), Type::Fn(_));
            if (direct || !own) && !self.settled(a) {
                self.runs_unseen(a);
            }
        }
        let calls_back = given.iter().any(|a| matches!(a.kind, ExprKind::Fn(_)));
        let plain = !matches!(*of, Type::Module(_) | Type::Service(_));
        if is_method && plain && !held && (!own || calls_back) && !self.settled(target) {
            self.runs_unseen(target);
        }
        let streams = |t: Ty| matches!(*t, Type::Stream(_));
        if streams(of) || given.iter().any(|a| streams(self.resolve(&self.type_at(a)))) {
            // A stream's own methods wait, and run what they were given when a
            // value is taken.
            for i in from..self.w.heard.len() {
                if let Ran::Def(d) = self.w.heard[i] {
                    self.w.effects.waits(d);
                }
            }
            self.takes_from_stream();
        }
        if self.w.heard.len() > from {
            let ran = self.w.heard[from..].to_vec();
            let shown = match &node.kind {
                ExprKind::Method(_, name, _) => name.clone(),
                _ => print::expr(target),
            };
            let line = node.pos.line;
            self.end_proofs(&ran, &|path| format!("{shown} on line {line} can change {path}, so take its value first"));
        }
    }

    pub(crate) fn takes_from_stream(&mut self) {
        let def = self.frame().def;
        self.w.effects.writes(def).streams = true;
        self.w.heard.push(Ran::Stream);
    }

    /// What taking the next value of a stream does to the proofs around it.
    pub(crate) fn next_value(&mut self, line: u32) {
        let from = self.w.heard.len();
        self.takes_from_stream();
        let ran = self.w.heard[from..].to_vec();
        self.end_proofs(&ran, &|path| format!("the stream on line {line} can change {path}, so take its value first"));
    }

    // ── what is written ────────────────────────────────────────────────

    /// Notes an assignment to a field, which any name for the same record sees.
    pub(crate) fn wrote_field(&mut self, target: &Expr, name: &str, value: &Ty) {
        let writes = Writes::field(name, self.may_be_missing(value));
        let def = self.frame().def;
        self.w.effects.writes(def).merge(&writes);
        let (shown, line) = (print::expr(target), target.pos.line);
        self.undo(&writes, &|path| format!("{shown} on line {line} may be {path}, so take its value first"));
    }

    pub(crate) fn wrote_name(&mut self, name: &str, value: &Ty) {
        let absent = self.may_be_missing(value);
        let Some(at) = self.scopes.iter().rposition(|s| s.contains_key(name)) else { return };
        let site = Self::site(name, &self.scopes[at][name]);
        note(&mut self.w.assigned, site.clone(), absent);
        let (def, depth) = (self.frame().def, self.frame().depth);
        if def != TOP && at < depth {
            note(&mut self.w.effects.writes(def).vars, site, absent);
        }
        // A parameter given another function no longer answers to the caller.
        if holds_fn(&self.resolve(value), &mut vec![]) {
            self.scopes.iter_mut().filter_map(|s| s.get_mut(name)).for_each(|b| b.param = None);
        }
    }

    // ── ending a proof ─────────────────────────────────────────────────

    pub(crate) fn proves(&mut self, name: &str) {
        if !self.w.proven.iter().any(|n| **n == *name) {
            self.w.proven.push(name.into());
        }
    }

    fn proofs(&self) -> Vec<(usize, Name, Binding)> {
        let mut out = Vec::new();
        for name in &self.w.proven {
            for (i, scope) in self.scopes.iter().enumerate() {
                if let Some(b) = scope.get(name).filter(|b| b.declared.as_ref().is_some_and(|d| *d != b.ty)) {
                    out.push((i, name.clone(), b.clone()));
                }
            }
        }
        out
    }

    pub(crate) fn end_proofs(&mut self, ran: &[Ran], why: &dyn Fn(&str) -> String) {
        if self.w.proven.is_empty() || self.proofs().is_empty() {
            return;
        }
        if let Some(facts) = self.w.facts.clone() {
            self.undo(&facts.of(ran), why);
        }
        let left = self.proofs();
        if !left.is_empty() {
            self.w.trusted.push((ran.to_vec(), left));
        }
    }

    fn undo(&mut self, writes: &Writes, why: &dyn Fn(&str) -> String) {
        for (i, name, b) in self.proofs() {
            let Some((ty, lost)) = self.undone(&name, &b, writes) else { continue };
            for fields in lost {
                let path = std::iter::once(&name).chain(&fields).map(|n| &**n).collect::<Vec<_>>().join(".");
                let now = fields.last().filter(|n| self.lookup(n).is_none());
                let hint = format!("{}, let {} = {path}", why(&path), now.map_or("now", |n| &**n));
                self.w.ended.push(Ended { site: Self::site(&name, &b), fields, why: hint });
            }
            if let Some(slot) = self.scopes[i].get_mut(&name) {
                slot.ty = ty;
            }
        }
    }

    /// A narrowed binding's type after these writes and the fields that lost
    /// their proof, or None when it keeps all of them.
    fn undone(&self, name: &str, b: &Binding, writes: &Writes) -> Option<(Ty, Vec<Vec<Name>>)> {
        let declared = b.declared.as_ref()?;
        let mut lost = Vec::new();
        let ty = match writes.vars.get(&Self::site(name, b)) {
            Some(absent) => {
                let ty = self.unproved(&b.ty, declared, *absent);
                if ty != self.resolve(&b.ty) {
                    lost.push(vec![]);
                }
                self.fields_undone(&ty, declared, writes, &mut vec![], &mut lost)
            }
            None => self.fields_undone(&b.ty, declared, writes, &mut vec![], &mut lost),
        };
        (!lost.is_empty()).then_some((ty, lost))
    }

    fn fields_undone(&self, now: &Ty, declared: &Ty, w: &Writes, path: &mut Vec<Name>, lost: &mut Vec<Vec<Name>>) -> Ty {
        let (now, declared) = (self.resolve(now), self.resolve(declared));
        let whole = if let Type::Opt(inner) = &*declared { self.resolve(inner) } else { declared.clone() };
        let (Type::Record(a), Type::Record(b)) = (&*now, &*whole) else { return now };
        if a == b {
            return now;
        }
        let mut fields = a.fields.clone();
        for f in &mut fields {
            let Some(d) = b.get(&f.name) else { continue };
            path.push(f.name.clone());
            f.ty = match w.to_field(&f.name) {
                Some(absent) => {
                    let ty = self.unproved(&f.ty, &d.ty, absent);
                    if ty != self.resolve(&f.ty) {
                        lost.push(path.clone());
                    }
                    ty
                }
                None => self.fields_undone(&f.ty, &d.ty, w, path, lost),
            };
            path.pop();
        }
        Rc::new(Type::Record(RecordType { fields }))
    }

    /// What is still known of a slot once something was written into it.
    fn unproved(&self, now: &Ty, declared: &Ty, absent: bool) -> Ty {
        let (now, declared) = (self.resolve(now), self.resolve(declared));
        match (&*now, &*declared) {
            (Type::Missing | Type::Opt(_), _) => declared,
            (_, Type::Opt(inner)) if !absent => self.resolve(inner),
            _ => declared,
        }
    }

    /// Whether these facts end a proof that the walk went on trusting.
    fn misplaced(&self, facts: &Facts) -> bool {
        self.w.trusted.iter().any(|(ran, proofs)| {
            let writes = facts.of(ran);
            proofs.iter().any(|(_, name, b)| self.undone(name, b, &writes).is_some())
        })
    }

    /// What the walk that just ended says about every function, or None when
    /// it already knew enough.
    pub(crate) fn learned(&mut self) -> Option<Rc<Facts>> {
        let mut services: FxHashMap<Name, Writes> = FxHashMap::default();
        let mut streams = Writes::default();
        let elsewhere = self.modules.iter().flat_map(|(_, m)| m.values.iter().map(|(_, b)| b));
        for b in elsewhere.chain(self.scopes[0].values().filter(|b| b.def.is_none())) {
            let Some(writes) = &b.writes else { continue };
            let made = if let Type::Fn(f) = &*b.ty { &f.ret } else { &b.ty };
            match &**made {
                Type::Layer(s) => {
                    services.entry(s.name.clone()).or_default().merge(writes);
                }
                Type::Stream(_) => {
                    streams.merge(writes);
                }
                _ => {}
            }
        }
        let defs = self.w.effects.solve_writes(&mut services, &mut streams);
        let (mut captured, mut anywhere) = (Writes::default(), Writes::default());
        for (id, def) in defs.iter().enumerate() {
            anywhere.fields.extend(def.fields.iter().filter(|(_, absent)| **absent).map(|(n, a)| (n.clone(), *a)));
            if id != TOP {
                def.vars.iter().for_each(|(s, a)| {
                    note(&mut captured.vars, s.clone(), *a);
                });
            }
        }
        anywhere.vars = self.w.assigned.clone();
        let facts = Rc::new(Facts { defs, services, streams, captured, anywhere });
        self.w.solved = Some(facts.clone());
        self.misplaced(&facts).then_some(facts)
    }

    // ── saying so ──────────────────────────────────────────────────────

    /// Remembers why a name or a field just read may be missing after a test
    /// said it was not.
    pub(crate) fn read_after(&mut self, node: &Expr, t: &Ty) {
        if self.w.ended.is_empty() || !matches!(**t, Type::Opt(_)) {
            return;
        }
        let path = access_path(node);
        let Some([root, fields @ ..]) = path.as_deref() else { return };
        let Some(b) = self.lookup(root) else { return };
        let site = Self::site(root, b);
        let same = |e: &&Ended| {
            e.site == site
                && e.fields.len() <= fields.len()
                && e.fields.iter().zip(fields).all(|(have, read)| **have == **read)
        };
        if let Some(e) = self.w.ended.iter().rev().find(same) {
            self.w.lapsed = Some(e.why.clone());
        }
    }

    /// Why the value a mistake is about may be missing, if a proof about it
    /// ended before this statement.
    pub(crate) fn lapse(&self, message: &str) -> Option<String> {
        self.w.lapsed.clone().filter(|_| message.contains('?') || message.contains("missing"))
    }

    /// Checks something that runs later than the lines around it, under only
    /// the proofs that nothing in the file ever ends.
    pub(crate) fn later<R>(&mut self, at: Span, f: impl FnOnce(&mut Self) -> R) -> R {
        let (heard, proven) = (self.w.heard.len(), self.w.proven.len());
        let (out, _) = self.apart(|c| {
            let why = |path: &str| format!("{path} can change before this function on line {} runs, so take its value outside", at.line);
            c.end_proofs(&[Ran::Later], &why);
            f(c)
        });
        self.w.heard.truncate(heard);
        self.w.proven.truncate(proven);
        out
    }
}
