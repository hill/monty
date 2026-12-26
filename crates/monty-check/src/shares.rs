//! Whether a value a constraint has judged can still be changed by something
//! that does not know the constraint.
//!
//! A list goes everywhere by reference, so `fn grow(xs: num[])` pushes to the
//! caller's own list. A constrained list fits `num[]`, which is right for a
//! function that reads and wrong for one that writes. So this walk over a
//! checked program follows what each function does to the values it is handed,
//! through other names, loops, closures and the calls it makes in turn. A
//! judged value is refused wherever a plain type would let it change, or let
//! something keep it and change it later.

use crate::algebra::{any_inner, open, widen};
use crate::beside::{lost, only_length, reader};
use crate::calls::CHANGES;
use crate::checker::Checker;
use crate::effects::Span;
use crate::expr::list_rule;
use crate::print;
use crate::signatures::Sig;
use crate::types::*;
use crate::Callee;
use monty_syntax::ast::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

/// Puts another value in a place the value has already.
const SET: u8 = 1;
/// Changes, or keeps, something inside one of those places.
const DEEP: u8 = 2;
/// Makes it longer or shorter.
const GROW: u8 = 4;
/// Holds on to it, so whoever has it next may do any of the others.
const KEEP: u8 = 8;
const ANYTHING: u8 = SET | DEEP | GROW | KEEP;

/// What is done to one value. What is done to a field of it, or inside one, is
/// kept apart where the field is known by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Use {
    whole: u8,
    fields: Vec<(Name, u8)>,
}

impl Use {
    fn add(&mut self, field: Option<&Name>, bits: u8) -> bool {
        if bits == 0 {
            return false;
        }
        let held = match field {
            None => &mut self.whole,
            Some(name) => match self.fields.iter().position(|(n, _)| n == name) {
                Some(i) => &mut self.fields[i].1,
                None => {
                    self.fields.push((name.clone(), 0));
                    &mut self.fields.last_mut().expect("it was just pushed").1
                }
            },
        };
        let before = std::mem::replace(held, *held | bits);
        *held != before
    }

    /// All that is done to it, or only what may touch the fields in `on`.
    fn to(&self, on: Option<&[Name]>) -> u8 {
        let counts = |name: &Name| on.is_none_or(|on| on.contains(name));
        self.fields.iter().filter(|(n, _)| counts(n)).fold(self.whole, |all, (_, bits)| all | bits)
    }
}

impl From<u8> for Use {
    fn from(whole: u8) -> Use {
        Use { whole, fields: vec![] }
    }
}

/// A parameter of some function in the file.
type Slot = usize;

/// How a value is reached from the one it came out of.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reach {
    Whole,
    /// One of its elements or fields, or something further in.
    Part,
    /// A new list or map of its elements.
    Shell,
    /// A list or a record written out around it.
    Boxed,
    /// Somewhere inside one of those.
    Loose,
}

impl Reach {
    /// What is done to the original when `bits` is done to this.
    fn through(self, bits: u8) -> u8 {
        let further = bits & (DEEP | KEEP) != 0;
        match self {
            Reach::Whole => bits,
            Reach::Part if bits != 0 => DEEP,
            Reach::Shell if further => DEEP,
            Reach::Boxed if further => KEEP,
            Reach::Loose if bits != 0 => KEEP,
            _ => 0,
        }
    }

    fn element(self) -> Self {
        match self {
            Reach::Boxed => Reach::Whole,
            Reach::Loose => Reach::Loose,
            _ => Reach::Part,
        }
    }

    fn copied(self) -> Self {
        match self {
            Reach::Whole | Reach::Part => Reach::Shell,
            other => other,
        }
    }

    fn boxed(self) -> Self {
        match self {
            Reach::Whole => Reach::Boxed,
            Reach::Part | Reach::Shell => Reach::Shell,
            _ => Reach::Loose,
        }
    }
}

/// A value under a constraint.
#[derive(Debug)]
struct Judged {
    path: String,
    /// Reads after "nothing would check".
    rule: String,
    /// What must not be done to it.
    harm: u8,
    ty: Ty,
    /// The constraint is part of its type, so a slot of that type keeps it.
    typed: bool,
    /// The fields of a record that its constraints speak of, where the others
    /// are free to change.
    on: Option<Vec<Name>>,
}

#[derive(Debug, Clone)]
enum Owner {
    Given(Slot),
    Judged(Rc<Judged>),
}

#[derive(Debug, Clone)]
struct Origin {
    owner: Owner,
    /// The field of the owner that it is, or came out of.
    field: Option<Name>,
    reach: Reach,
}

impl Origin {
    fn whole(owner: Owner) -> Origins {
        vec![Origin { owner, field: None, reach: Reach::Whole }]
    }
}

type Origins = Vec<Origin>;

/// A function, as far as anybody can see into it.
#[derive(Debug, Clone, Default)]
enum Seen {
    /// Its parameters start here.
    Here(Slot),
    /// From another module, with what it does already worked out.
    Elsewhere(Rc<[Use]>),
    #[default]
    No,
}

#[derive(Debug, Clone, Default)]
struct Local {
    from: Origins,
    calls: Seen,
}

#[derive(Debug, Clone)]
enum Does {
    Now(Use),
    /// Whatever the function does to that parameter.
    Passes(Slot),
}

/// Something done to a judged value, looked at once every function is known.
struct Case {
    judged: Rc<Judged>,
    field: Option<Name>,
    reach: Reach,
    does: Does,
    at: Span,
    /// The function that does it, or nothing for the line itself.
    by: Option<String>,
    inside: Option<(Name, Span)>,
}

struct Shares<'c> {
    c: &'c mut Checker,
    scopes: Vec<FxHashMap<Name, Local>>,
    /// Functions a derive wrote, by the module they are reached through.
    derived: FxHashMap<Name, FxHashMap<Name, Seen>>,
    bits: Vec<Use>,
    passes: Vec<(Slot, Option<Name>, Reach, Slot)>,
    cases: Vec<Case>,
    /// The parameters of the functions that calls between them could reach
    /// before their bodies are walked.
    ahead: FxHashMap<(u32, u32, u32), Slot>,
    hooks: Vec<(bool, Block)>,
}

/// Whether a value of this type can change in place, or holds one that can.
fn mutable(t: &Ty, within: &mut Vec<Ty>) -> bool {
    match &**t {
        Type::List(_) | Type::Map(..) | Type::Set(_) | Type::Table(_) | Type::Record(_) | Type::Param(..) => true,
        Type::Rec(..) => {
            if within.contains(t) {
                return false;
            }
            within.push(t.clone());
            mutable(&open(t), within)
        }
        Type::Refined(r) => mutable(&r.base, within),
        Type::Fn(_) | Type::Module(_) | Type::Service(_) | Type::Layer(_) => false,
        _ => any_inner(t, &mut |x| mutable(x, within)),
    }
}

fn changes(t: &Ty) -> bool {
    mutable(t, &mut vec![])
}

fn present(t: &Ty) -> Ty {
    let t = open(t);
    if let Type::Opt(x) = &*t { open(x) } else { t }
}

fn elements_change(t: &Ty) -> bool {
    match &*present(&widen(&present(t))) {
        Type::List(x) | Type::Set(x) | Type::Table(x) | Type::Map(_, x) => changes(x),
        Type::Record(r) => r.fields.iter().any(|f| changes(&f.ty)),
        _ => true,
    }
}

/// Whether a value of type `have` loses a constraint in a slot of type `want`.
/// A plain number or string is copied, so its own constraint is lost only
/// where it is `held` by something that can change.
fn forgets(have: &Ty, want: &Ty, held: bool, depth: usize) -> bool {
    if depth > 16 || have == want {
        return false;
    }
    let (have, want) = (present(have), present(want));
    let inner = |a: &Ty, b: &Ty, held: bool| forgets(a, b, held, depth + 1);
    match (&*have, &*want) {
        (_, Type::Refined(_) | Type::Var(_) | Type::Param(..)) => false,
        (Type::Refined(_), _) => held || list_rule(&have).is_some(),
        (Type::Tuple(a), Type::Tuple(b)) => a.iter().zip(b).any(|(a, b)| inner(a, b, held)),
        (Type::Stream(a), Type::Stream(b)) | (Type::Dist(a), Type::Dist(b)) => inner(a, b, false),
        (Type::List(a), Type::List(b)) | (Type::Set(a), Type::Set(b)) | (Type::Table(a), Type::Table(b)) => {
            inner(a, b, true)
        }
        (Type::Col(a), Type::Col(b)) => inner(a, b, true),
        (Type::Map(k, v), Type::Map(l, w)) => inner(k, l, true) || inner(v, w, true),
        (Type::Record(a), Type::Record(b)) => {
            !lost(a, b).is_empty() || a.fields.iter().any(|f| b.get(&f.name).is_some_and(|g| inner(&f.ty, &g.ty, true)))
        }
        _ => false,
    }
}

fn block_value(body: &[Stmt]) -> Option<(&[Stmt], &Expr)> {
    let (last, rest) = body.split_last()?;
    if let StmtKind::Expr(e) = &last.kind { Some((rest, e)) } else { None }
}

fn merge(mut a: Origins, b: Origins) -> Origins {
    a.extend(b);
    a
}

/// The same values, each noted as the field of its owner that it is about to be
/// taken out of.
fn field(from: Origins, name: &str) -> Origins {
    let named = |o: Origin| match o.field {
        None if o.reach == Reach::Whole => Origin { field: Some(name.into()), ..o },
        _ => o,
    };
    from.into_iter().map(named).collect()
}

fn each(from: Origins, f: fn(Reach) -> Reach) -> Origins {
    from.into_iter().map(|o| Origin { reach: f(o.reach), ..o }).collect()
}

impl Checker {
    /// Refuses every way a judged value could change unseen, and notes what
    /// each function does to its parameters for the files that use it.
    pub(crate) fn check_shares(&mut self, stmts: &[Stmt]) {
        let mut walk = Shares {
            c: self,
            scopes: vec![FxHashMap::default()],
            derived: FxHashMap::default(),
            bits: vec![],
            passes: vec![],
            cases: vec![],
            ahead: FxHashMap::default(),
            hooks: vec![],
        };
        walk.declare(stmts);
        for s in stmts {
            if let StmtKind::Module { name, body } = &s.kind {
                walk.declare_derived(name, s.pos, body);
            }
        }
        stmts.iter().for_each(|s| walk.stmt(s));
        walk.settle();
        walk.finish();
    }
}

impl Shares<'_> {
    // ── the answer ─────────────────────────────────────────────────────

    fn settle(&mut self) {
        loop {
            let mut grew = false;
            for (from, field, reach, to) in &self.passes {
                let to = self.bits[*to].clone();
                let from = &mut self.bits[*from];
                if field.is_none() && *reach == Reach::Whole {
                    grew |= from.add(None, to.whole);
                    to.fields.iter().for_each(|(name, bits)| grew |= from.add(Some(name), *bits));
                } else {
                    grew |= from.add(field.as_ref(), reach.through(to.to(None)));
                }
            }
            if !grew {
                return;
            }
        }
    }

    fn finish(mut self) {
        let mut said = FxHashSet::default();
        for case in std::mem::take(&mut self.cases) {
            let j = &case.judged;
            let does = match &case.does {
                Does::Now(does) => does,
                Does::Passes(slot) => &self.bits[*slot],
            };
            let bits = match (&case.field, &j.on) {
                (Some(field), Some(on)) if !on.contains(field) => 0,
                (None, on) if case.reach == Reach::Whole => does.to(on.as_deref()),
                _ => case.reach.through(does.to(None)),
            };
            let harm = bits & j.harm;
            if harm == 0 || !said.insert((case.at.line, case.at.col, j.path.clone())) {
                continue;
            }
            let Judged { path, rule, .. } = &**j;
            let message = match &case.by {
                Some(by) if harm == KEEP => format!("{by} can keep {path}, and nothing would check {rule} again"),
                Some(by) => format!("{by} can change {path}, and nothing would check {rule} again"),
                None if harm & KEEP != 0 => {
                    format!("this is {path} itself under a plain type, and nothing would check {rule} again")
                }
                None => format!("this would change {path} in place, and nothing would check {rule} again"),
            };
            let copy = match &*present(&widen(&present(&j.ty))) {
                Type::List(x)
                    if matches!(*open(x), Type::Record(_)) && (harm == DEEP || list_rule(&present(&j.ty)).is_none()) =>
                {
                    format!("copy the rows as well, {path}.map(fn(x) => {{...x}})")
                }
                Type::List(_) => format!("copy it, {path}[:]"),
                Type::Record(r) => {
                    // A spread shares the lists, so each needs a copy too.
                    let on = |f: &&Field| j.on.as_ref().is_none_or(|on| on.contains(&f.name));
                    let lists = r.fields.iter().filter(|f| matches!(*present(&widen(&present(&f.ty))), Type::List(_)));
                    let lists: String = lists.filter(on).map(|f| format!(", {0}: {path}.{0}[:]", f.name)).collect();
                    format!("copy it, {{...{path}{lists}}}")
                }
                _ => "copy it first".into(),
            };
            let within = std::mem::replace(&mut self.c.w.inside, case.inside);
            self.c.error_try(case.at, message, copy);
            self.c.w.inside = within;
        }
        if !self.c.w.out.diags.is_empty() {
            self.c.w.out.diags.sort_by_key(|d| (d.line, d.col));
            return;
        }
        let bits = self.bits;
        let known = |f: &Seen, t: &Ty| match f {
            Seen::Here(first) => {
                let count = if let Type::Fn(f) = &**t { f.params.len() } else { 0 };
                Some(bits[*first..*first + count].into())
            }
            Seen::Elsewhere(bits) => Some(bits.clone()),
            Seen::No => None,
        };
        for (name, local) in &self.scopes[0] {
            if let Some(b) = self.c.scopes[0].get_mut(name) {
                b.uses = known(&local.calls, &b.ty);
            }
        }
        for d in &mut self.c.derived {
            let Some(fns) = self.derived.get(&d.id) else { continue };
            for (name, seen) in fns {
                if let Some(b) = d.scope.get_mut(name) {
                    b.uses = known(seen, &b.ty);
                }
            }
        }
    }

    // ── names ──────────────────────────────────────────────────────────

    fn bind(&mut self, name: &str, local: Local) {
        self.scopes.last_mut().expect("the top level never closes").insert(name.into(), local);
    }

    fn local(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn slots_for(&mut self, pos: Pos, count: usize) -> Slot {
        let first = self.bits.len();
        let slot = *self.ahead.entry(self.written_at(pos)).or_insert(first);
        if slot == first {
            self.bits.resize(first + count, Use::default());
        }
        slot
    }

    /// A derived module's own positions start again from 1.
    fn written_at(&self, pos: Pos) -> (u32, u32, u32) {
        (self.c.w.inside.as_ref().map_or(0, |(_, at)| at.line), pos.line, pos.col)
    }

    /// Names the functions of a block before any body is walked, since one may
    /// call another further down.
    fn declare(&mut self, body: &[Stmt]) {
        for s in body {
            let (name, pos, count) = match &s.kind {
                StmtKind::Fn(f) => (&f.sig.name, f.sig.pos, f.sig.params.len()),
                StmtKind::Layer(l) => (&l.name, s.pos, l.params.len()),
                StmtKind::NativeFn(sig) => {
                    // A native works on its own copy of what it is handed.
                    self.bind(&sig.name, Local { calls: Seen::Elsewhere(Rc::new([])), ..Local::default() });
                    continue;
                }
                StmtKind::Foreign { decls, .. } => {
                    for d in decls {
                        if let ForeignDecl::Fn { name, .. } = d {
                            self.bind(name, Local { calls: Seen::Elsewhere(Rc::new([])), ..Local::default() });
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            let first = self.slots_for(pos, count);
            self.bind(name, Local { calls: Seen::Here(first), ..Local::default() });
        }
    }

    fn declare_derived(&mut self, name: &str, at: Pos, body: &[Stmt]) {
        self.in_derived(name, at, |w| {
            w.scopes.push(FxHashMap::default());
            w.declare(body);
            let names = w.scopes.pop().unwrap_or_default();
            let id = w.c.derived_id(name);
            w.derived.insert(id, names.into_iter().map(|(n, l)| (n, l.calls)).collect());
        });
    }

    fn in_derived(&mut self, name: &str, at: Pos, f: impl FnOnce(&mut Self)) {
        let before = self.c.w.inside.replace((name.into(), at.into()));
        f(self);
        self.c.w.inside = before;
    }

    fn within(&mut self, f: impl FnOnce(&mut Self)) {
        self.scopes.push(FxHashMap::default());
        f(self);
        self.scopes.pop();
    }

    // ── what is done to a value ────────────────────────────────────────

    fn does(&mut self, from: &Origins, does: Does, at: Span, by: Option<&str>) {
        for o in from {
            match (&o.owner, &does) {
                (Owner::Given(slot), Does::Now(done)) => {
                    self.bits[*slot].add(o.field.as_ref(), o.reach.through(done.to(None)));
                }
                (Owner::Given(slot), Does::Passes(to)) => self.passes.push((*slot, o.field.clone(), o.reach, *to)),
                (Owner::Judged(j), _) => self.cases.push(Case {
                    judged: j.clone(),
                    field: o.field.clone(),
                    reach: o.reach,
                    does: does.clone(),
                    at,
                    by: by.map(String::from),
                    inside: self.c.w.inside.clone(),
                }),
            }
        }
    }

    fn hand(&mut self, from: &Origins, to: &Seen, i: usize, at: Span, by: &str) {
        let does = match to {
            Seen::Here(first) => Does::Passes(first + i),
            Seen::Elsewhere(bits) => Does::Now(bits.get(i).cloned().unwrap_or_default()),
            Seen::No => Does::Now(ANYTHING.into()),
        };
        self.does(from, does, at, Some(by));
    }

    fn keep(&mut self, value: &Expr, want: Option<&Ty>) {
        let from = self.value(value, want);
        self.does(&from, Does::Now(KEEP.into()), value.into(), None);
    }

    fn type_of(&self, e: &Expr) -> Ty {
        self.c.resolve(&self.c.type_at(e))
    }

    fn slot_of(&self, e: &Expr) -> Ty {
        self.c.w.slots.get(&e.id).map_or_else(|| self.type_of(e), |t| self.c.resolve(t))
    }

    /// The constraint on a value reached by its own path, or given back by a
    /// call that may be giving back something it holds.
    fn judged(&self, e: &Expr) -> Option<Judged> {
        let ty = self.type_of(e);
        let path = print::expr(e);
        if let Some(r) = list_rule(&present(&ty)) {
            let deep = if elements_change(&ty) { DEEP } else { 0 };
            let harm = if only_length(r) { GROW | KEEP } else { SET | GROW | KEEP | deep };
            let rule = self.c.pretty(&present(&ty));
            return Some(Judged { path, rule, harm, ty, typed: true, on: None });
        }
        if !matches!(e.kind, ExprKind::Attr(..) | ExprKind::Index(..)) {
            return None;
        }
        let (.., rule, _) = self.c.beside(e, true)?;
        let inner = self.c.beside(e, false).is_some();
        let harm = if inner { ANYTHING & !if elements_change(&ty) { 0 } else { DEEP } } else { GROW | KEEP };
        Some(Judged { path, rule: format!("that {rule}"), harm, ty, typed: false, on: None })
    }

    /// Where a value came from, when it is used in place.
    fn place(&mut self, e: &Expr) -> Origins {
        let mut from = self.reached(e);
        if !changes(&self.type_of(e)) {
            return vec![];
        }
        let named = match &e.kind {
            ExprKind::Name(_) | ExprKind::Attr(..) | ExprKind::Index(..) | ExprKind::Method(..) => true,
            ExprKind::Call(..) => !matches!(self.c.w.out.calls.get(&e.id), Some(Callee::Builtin(_))),
            _ => false,
        };
        if let Some(j) = self.judged(e).filter(|_| named) {
            from.push(Origin { owner: Owner::Judged(Rc::new(j)), field: None, reach: Reach::Whole });
        }
        from
    }

    /// Where a value came from, when it goes into a slot.
    fn value(&mut self, e: &Expr, want: Option<&Ty>) -> Origins {
        let want = want.cloned().unwrap_or_else(|| self.slot_of(e));
        let parts = |w: &mut Self, a: &Expr, b: &Expr| merge(w.value(a, Some(&want)), w.value(b, Some(&want)));
        match &e.kind {
            ExprKind::If { cond, then, other } => {
                self.place(cond);
                return parts(self, then, other);
            }
            ExprKind::Binary(BinOp::Coalesce, a, b) => return parts(self, a, b),
            ExprKind::Match(subject, arms) => return self.arms(subject, arms, Some(&want)),
            ExprKind::Provide(layers, body) => {
                layers.iter().for_each(|l| {
                    self.place(l);
                });
                let mut from = vec![];
                self.within(|w| from = w.block(body, Some(&want)));
                return from;
            }
            ExprKind::List(_) | ExprKind::Tuple(_) | ExprKind::Record(_) => return self.written(e, &want),
            _ => {}
        }
        let have = self.type_of(e);
        let mut from = self.place(e);
        let forgotten = forgets(&have, &want, false, 0);
        let own = |o: &Origin| matches!(&o.owner, Owner::Judged(j) if j.typed) && o.reach == Reach::Whole;
        // A name with a plain type may still stand for a judged value, and only
        // a type that says so carries the constraint on.
        let carried = !forgotten && list_rule(&present(&have)).is_some();
        from.retain(|o| !carried || !own(o));
        if forgotten && !from.iter().any(own) {
            from.extend(Origin::whole(self.losing(print::expr(e), &have, &want)));
        }
        if let (Type::Fn(have), Type::Fn(want)) = (&*have, &*want) {
            self.fits_function(e, have, want);
        }
        from
    }

    /// A value whose type says more than the slot it goes into.
    fn losing(&self, path: String, have: &Ty, want: &Ty) -> Owner {
        let ty = present(have);
        let deep = if elements_change(have) { DEEP } else { 0 };
        let mut harm = SET | GROW | KEEP | deep;
        let mut rule = self.c.pretty(have);
        let mut on = None;
        match (&*ty, &*present(want)) {
            (Type::Record(a), Type::Record(b)) => {
                let lost = lost(a, b);
                let inner = |f: &&Field| b.get(&f.name).is_some_and(|g| forgets(&f.ty, &g.ty, true, 0));
                let first = lost.first().map(|(f, _)| *f).or_else(|| a.fields.iter().find(inner));
                if let Some(f) = first {
                    rule = format!("that {} is {}", f.name, self.c.pretty(&f.ty));
                }
                let read = lost.iter().flat_map(|(_, on)| on.iter().map(|n| Name::from(*n)));
                on = Some(read.chain(a.fields.iter().filter(inner).map(|f| f.name.clone())).collect());
            }
            _ if list_rule(&ty).is_some_and(only_length) => harm = GROW | KEEP,
            _ => {}
        }
        Owner::Judged(Rc::new(Judged { path, rule, harm, ty: have.clone(), typed: true, on }))
    }

    /// A function stands in for one that will be handed judged values, so what
    /// it does to its parameters has to respect them.
    fn fits_function(&mut self, e: &Expr, have: &FnType, want: &FnType) {
        let seen = self.callable(e);
        let shown = print::expr(e);
        let by = if matches!(e.kind, ExprKind::Fn(_)) { "this function" } else { &shown };
        for (i, (given, takes)) in want.params.iter().zip(&have.params).enumerate() {
            let (given, takes) = (self.c.resolve(given), self.c.resolve(takes));
            if !forgets(&given, &takes, false, 0) {
                continue;
            }
            let path = have.meta.names.get(i).filter(|n| !n.is_empty()).map_or("its argument".into(), |n| n.to_string());
            let from = Origin::whole(self.losing(path, &given, &takes));
            self.hand(&from, &seen, i, e.into(), by);
        }
        let (gives, wanted) = (self.c.resolve(&have.ret), self.c.resolve(&want.ret));
        if forgets(&gives, &wanted, false, 0) {
            let rule = self.c.pretty(&gives);
            let j = Judged { path: "what it gives back".into(), rule, harm: ANYTHING, ty: gives, typed: true, on: None };
            let from = Origin::whole(Owner::Judged(Rc::new(j)));
            self.does(&from, Does::Now(ANYTHING.into()), e.into(), Some("whoever calls this"));
        }
    }

    /// A list, tuple or record written out, which holds what was put in it.
    fn written(&mut self, e: &Expr, want: &Ty) -> Origins {
        let whole = present(&widen(&present(want)));
        let mut from = vec![];
        match &e.kind {
            ExprKind::List(items) => {
                let want = if let Type::List(x) = &*whole { Some(x) } else { None };
                items.iter().for_each(|i| from.extend(self.value(i, want)));
            }
            ExprKind::Tuple(items) => {
                let want = if let Type::Tuple(xs) = &*whole { &xs[..] } else { &[] };
                items.iter().enumerate().for_each(|(i, x)| from.extend(self.value(x, want.get(i))));
            }
            ExprKind::Record(items) => {
                let slot = |name: &str| match &*whole {
                    Type::Record(r) => r.get(name).map(|f| f.ty.clone()),
                    Type::Map(_, v) => Some(v.clone()),
                    _ => None,
                };
                for (i, item) in items.iter().enumerate() {
                    match item {
                        RecordItem::Field(name, v) => from.extend(self.value(v, slot(name).as_ref())),
                        RecordItem::Spread(v) => {
                            // A field written after the spread takes the place of its own.
                            let replaced = |name: &str| {
                                items[i + 1..].iter().any(|i| matches!(i, RecordItem::Field(n, _) if n == name))
                            };
                            from.extend(self.spread(v, &whole, &replaced));
                        }
                    }
                }
            }
            _ => {}
        }
        each(from, Reach::boxed)
    }

    /// A spread shares each field that can change, and the record it goes into
    /// may lack the constraint that field was judged by.
    fn spread(&mut self, v: &Expr, into: &Ty, replaced: &dyn Fn(&str) -> bool) -> Origins {
        let place = self.place(v);
        let Type::Record(r) = &*present(&widen(&self.type_of(v))) else { return each(place, Reach::element) };
        if !r.fields.iter().any(|f| changes(&f.ty)) {
            return vec![];
        }
        let mut from = each(place, Reach::element);
        let ruled = |name: &str| match into {
            t if matches!(**t, Type::Record(_)) => {
                let Type::Record(b) = &**t else { return false };
                b.get(name).is_some_and(|f| matches!(*f.ty, Type::Refined(_)))
            }
            _ => false,
        };
        for f in r.fields.iter().filter(|f| changes(&f.ty) && !replaced(&f.name)) {
            let own = list_rule(&f.ty).filter(|_| !ruled(&f.name)).map(|rule| (f, only_length(rule)));
            let beside = reader(r, &f.name).filter(|(by, _)| !ruled(&by.name));
            let Some((by, length)) = own.or(beside) else { continue };
            let deep = if elements_change(&f.ty) { DEEP } else { 0 };
            let j = Judged {
                path: format!("{}.{}", print::expr(v), f.name),
                rule: format!("that {} is {}", by.name, self.c.pretty(&by.ty)),
                harm: if length { GROW | KEEP } else { SET | GROW | KEEP | deep },
                ty: f.ty.clone(),
                typed: false,
                on: None,
            };
            from.push(Origin { owner: Owner::Judged(Rc::new(j)), field: None, reach: Reach::Whole });
        }
        from
    }

    /// Where an expression's value came from, apart from any constraint on the
    /// expression itself.
    fn reached(&mut self, e: &Expr) -> Origins {
        match &e.kind {
            ExprKind::Name(n) => self.local(n).map(|l| l.from.clone()).unwrap_or_default(),
            ExprKind::Attr(x, name) => {
                let from = self.place(x);
                each(field(from, name), Reach::element)
            }
            ExprKind::Maybe(x) => self.place(x),
            ExprKind::Index(x, i) => {
                self.place(i);
                let from = self.place(x);
                // A row read out of a table is a copy of it.
                let row = matches!(&*present(&self.type_of(x)), Type::Table(_));
                each(from, if row { Reach::copied } else { Reach::element })
            }
            ExprKind::Slice(x, a, b) => {
                [a, b].into_iter().flatten().for_each(|i| {
                    self.place(i);
                });
                each(self.place(x), Reach::copied)
            }
            ExprKind::Pick(x, a, b) => {
                self.place(x);
                for axis in [a, b] {
                    let ends: Vec<&Expr> = match &**axis {
                        Axis::At(e) => vec![e],
                        Axis::Span(a, b) => a.iter().chain(b).collect(),
                    };
                    ends.into_iter().for_each(|i| {
                        self.place(i);
                    });
                }
                vec![]
            }
            // A conversion builds its value anew.
            ExprKind::As { expr, .. } => {
                match &expr.kind {
                    ExprKind::Record(_) | ExprKind::List(_) | ExprKind::Tuple(_) => self.value(expr, None),
                    _ => self.place(expr),
                };
                vec![]
            }
            ExprKind::Unary(_, x) => {
                self.place(x);
                vec![]
            }
            ExprKind::Binary(op, a, b) => {
                let from = merge(self.place(a), self.place(b));
                if *op == BinOp::Coalesce { from } else { each(from, Reach::copied) }
            }
            ExprKind::Near { left, right, within } => {
                [Some(left), Some(right), within.as_ref()].into_iter().flatten().for_each(|x| {
                    self.place(x);
                });
                vec![]
            }
            ExprKind::FString(parts) => {
                for p in parts {
                    if let FPart::Expr(x) = p {
                        self.place(x);
                    }
                }
                vec![]
            }
            ExprKind::Fn(f) => {
                self.function(e.pos, &f.params, &f.body);
                vec![]
            }
            ExprKind::Call(..) | ExprKind::Method(..) => self.call(e),
            ExprKind::If { .. } | ExprKind::Match(..) | ExprKind::Provide(..) | ExprKind::List(_)
            | ExprKind::Tuple(_) | ExprKind::Record(_) => self.value(e, None),
            _ => vec![],
        }
    }

    fn arms(&mut self, subject: &Expr, arms: &[Arm], want: Option<&Ty>) -> Origins {
        let from = self.place(subject);
        let ty = self.type_of(subject);
        let mut out = vec![];
        for arm in arms {
            self.within(|w| {
                w.pattern(&arm.pattern, &ty, &from);
                arm.guard.iter().for_each(|g| {
                    w.place(g);
                });
                out.extend(match &arm.body {
                    ArmBody::Expr(e) => w.value(e, want),
                    ArmBody::Block(b) => w.block(b, want),
                });
            });
        }
        out
    }

    /// Walks a block in the scope that is open, and gives back its value.
    fn block(&mut self, body: &[Stmt], want: Option<&Ty>) -> Origins {
        self.declare(body);
        match block_value(body) {
            Some((rest, last)) => {
                rest.iter().for_each(|s| self.stmt(s));
                self.value(last, want)
            }
            None => {
                body.iter().for_each(|s| self.stmt(s));
                vec![]
            }
        }
    }

    // ── patterns ───────────────────────────────────────────────────────

    fn pattern(&mut self, p: &Pattern, ty: &Ty, from: &Origins) {
        let ty = present(&widen(&present(&self.c.resolve(ty))));
        let inner = |f: fn(Reach) -> Reach| each(from.clone(), f);
        match &p.kind {
            PatternKind::Bind(name) => {
                let from = if changes(&ty) { from.clone() } else { vec![] };
                self.bind(name, Local { from, calls: Seen::No });
            }
            PatternKind::Or(options) => options.iter().for_each(|p| self.pattern(p, &ty, from)),
            PatternKind::Record(fields, rest) => {
                for (name, p) in fields {
                    let mut from = each(field(from.clone(), name), Reach::element);
                    let mut held = ty.clone();
                    if let Type::Record(r) = &*ty {
                        held = r.get(name).map_or(held, |f| f.ty.clone());
                        if let Some((by, length)) = reader(r, name).filter(|_| changes(&held)) {
                            let deep = if elements_change(&held) { DEEP } else { 0 };
                            let j = Judged {
                                path: name.clone(),
                                rule: format!("that {} is {}", by.name, self.c.pretty(&by.ty)),
                                harm: if length { GROW | KEEP } else { SET | GROW | KEEP | deep },
                                ty: held.clone(),
                                typed: false,
                                on: None,
                            };
                            from.push(Origin { owner: Owner::Judged(Rc::new(j)), field: None, reach: Reach::Whole });
                        }
                    }
                    self.pattern(p, &held, &from);
                }
                if let Some(rest) = rest {
                    self.bind(&rest.name, Local { from: inner(Reach::copied), calls: Seen::No });
                }
            }
            PatternKind::List(items, rest) => {
                let held = if let Type::List(x) = &*ty { x.clone() } else { ty.clone() };
                items.iter().for_each(|p| self.pattern(p, &held, &inner(Reach::element)));
                if let Some(rest) = rest {
                    self.bind(&rest.name, Local { from: inner(Reach::copied), calls: Seen::No });
                }
            }
            PatternKind::Tuple(items) => {
                for (i, p) in items.iter().enumerate() {
                    let held = match &*ty {
                        Type::Tuple(xs) => xs.get(i).cloned(),
                        _ => None,
                    };
                    self.pattern(p, &held.unwrap_or_else(|| ty.clone()), &inner(Reach::element));
                }
            }
            PatternKind::Wild | PatternKind::Lit(_) | PatternKind::Missing => {}
        }
    }

    // ── functions and calls ────────────────────────────────────────────

    fn function(&mut self, pos: Pos, params: &[Param], body: &[Stmt]) {
        let first = self.slots_for(pos, params.len());
        self.within(|w| {
            w.params(first, params);
            w.declare(body);
            body.iter().for_each(|s| w.stmt(s));
        });
    }

    fn params(&mut self, first: Slot, params: &[Param]) {
        for (i, p) in params.iter().enumerate() {
            p.default.iter().for_each(|d| {
                self.place(d);
            });
            let from = Origin::whole(Owner::Given(first + i));
            match &p.pattern {
                // What a pattern takes apart was typed as it was bound.
                Some(pattern) => pattern.names().into_iter().for_each(|n| {
                    self.bind(n, Local { from: each(from.clone(), Reach::element), calls: Seen::No });
                }),
                None => self.bind(&p.name, Local { from, calls: Seen::No }),
            }
        }
    }

    /// The function an expression stands for.
    fn callable(&self, e: &Expr) -> Seen {
        match &e.kind {
            ExprKind::Fn(_) => {
                self.ahead.get(&self.written_at(e.pos)).map_or(Seen::No, |s| Seen::Here(*s))
            }
            ExprKind::Name(n) => match self.local(n) {
                Some(local) => local.calls.clone(),
                None => self.c.lookup(n).and_then(|b| b.uses.clone()).map_or(Seen::No, Seen::Elsewhere),
            },
            ExprKind::Attr(x, name) => self.member(&self.type_of(x), name),
            _ => Seen::No,
        }
    }

    /// A function reached through a module, or through what a derive wrote.
    fn member(&self, t: &Ty, name: &str) -> Seen {
        let Type::Module(m) = &**t else { return Seen::No };
        if let Some(seen) = self.derived.get(&m.name).and_then(|d| d.get(name)) {
            return seen.clone();
        }
        let known = |key: &str| {
            let module = self.c.modules.iter().map(|(_, m)| m.clone()).find(|m| *m.key == *key);
            module.or_else(|| self.c.loader.module(key))
        };
        if let Some(module) = known(&m.name) {
            let b = module.values.iter().find(|(n, _)| **n == *name);
            return b.and_then(|(_, b)| b.uses.clone()).map_or(Seen::No, Seen::Elsewhere);
        }
        let derived = self.c.derived.iter().find(|d| d.id == m.name);
        derived.and_then(|d| d.get(name)?.uses.clone()).map_or(Seen::No, Seen::Elsewhere)
    }

    fn call(&mut self, e: &Expr) -> Origins {
        let (target, method, args) = match &e.kind {
            ExprKind::Call(f, args) => (&**f, None, args),
            ExprKind::Method(obj, name, args) => (&**obj, Some(name.as_str()), args),
            _ => return vec![],
        };
        let all: Vec<&Expr> = args.positional.iter().chain(args.named.iter().map(|(_, v)| v)).collect();
        let at = Span::from(e);
        let callee = self.c.w.out.calls.get(&e.id).cloned();
        let shown = method.map_or_else(|| print::expr(target), String::from);
        let seen = match (&callee, method) {
            (Some(Callee::Builtin(name)), _) => {
                let from = all.iter().fold(vec![], |from, a| merge(from, self.place(a)));
                // Both copy the values out of the lists they are built from.
                if matches!(*name, "Table" | "Column") {
                    return each(from, |_| Reach::Shell);
                }
                return each(from, self.given_back(e));
            }
            (Some(Callee::Method(name)), _) => return self.core_method(e, target, name, args),
            (Some(Callee::Op { .. }), _) => {
                for a in all {
                    let from = self.value(a, None);
                    self.does(&from, Does::Now(ANYTHING.into()), a.into(), Some(&format!("a layer behind {shown}")));
                }
                return vec![];
            }
            (Some(Callee::Function { module, name }), _) if module.is_empty() => {
                self.scopes[0].get(name).map_or_else(
                    || self.c.scopes[0].get(name).and_then(|b| b.uses.clone()).map_or(Seen::No, Seen::Elsewhere),
                    |l| l.calls.clone(),
                )
            }
            (Some(Callee::Function { module, name }), _) => {
                let m = Rc::new(Type::Module(Rc::new(ModuleType { name: module.clone(), values: vec![] })));
                self.member(&m, name)
            }
            (_, Some(name)) => {
                let of = self.type_of(target);
                self.place(target);
                self.member(&of, name)
            }
            (_, None) => {
                self.place(target);
                self.callable(target)
            }
        };
        let applied = self.c.w.applied.get(&e.id).map(|t| self.c.resolve(t));
        let Some(Type::Fn(f)) = applied.as_deref() else {
            for a in all {
                let from = self.value(a, None);
                self.hand(&from, &Seen::No, 0, a.into(), &shown);
            }
            return vec![];
        };
        let receiver = matches!(callee, Some(Callee::Function { .. })).then_some(target);
        let mut given: Vec<(usize, &Expr)> = receiver.into_iter().chain(&args.positional).enumerate().collect();
        for (name, v) in &args.named {
            given.extend(f.meta.names.iter().position(|n| **n == **name).map(|i| (i, v)));
        }
        for (i, a) in given {
            let from = self.value(a, f.params.get(i));
            // A method call has its position at the name, and the argument is
            // easier to find by its own.
            let place = if receiver.is_some_and(|r| r.id == a.id) { at } else { a.into() };
            self.hand(&from, &seen, i, place, &shown);
        }
        vec![]
    }

    /// How the value a builtin or a method gives back holds what it was given.
    fn given_back(&self, e: &Expr) -> fn(Reach) -> Reach {
        match &*present(&self.type_of(e)) {
            Type::List(_) | Type::Map(..) | Type::Set(_) | Type::Table(_) | Type::Stream(_) | Type::Dist(_) => Reach::copied,
            _ => Reach::element,
        }
    }

    fn core_method(&mut self, e: &Expr, obj: &Expr, name: &str, args: &Args) -> Origins {
        let of = present(&widen(&present(&self.type_of(obj))));
        let from = self.place(obj);
        let table = matches!(*of, Type::Table(_) | Type::Col(_));
        let sig: Option<&'static Sig> = self.c.core_method(&of, name);
        let grows = sig.is_some_and(|s| CHANGES.contains(&(s.key, s.name)));
        if grows {
            self.does(&from, Does::Now(GROW.into()), e.into(), Some(name));
        }
        let mut back = if table { each(from.clone(), Reach::copied) } else { from.clone() };
        for a in args.positional.iter().chain(args.named.iter().map(|(_, v)| v)) {
            let given = self.value(a, None);
            if let Type::Fn(f) = &*self.type_of(a) {
                let seen = self.callable(a);
                let by = if matches!(a.kind, ExprKind::Fn(_)) { "this function".into() } else { print::expr(a) };
                let element = each(from.clone(), if table { Reach::copied } else { Reach::element });
                for (i, p) in f.params.iter().enumerate() {
                    if changes(&self.c.resolve(p)) {
                        self.hand(&element, &seen, i, a.into(), &by);
                    }
                }
            } else if grows {
                let given = if table { each(given, Reach::copied) } else { given };
                self.does(&given, Does::Now(KEEP.into()), a.into(), None);
            } else if name == "reduce" {
                back = given;
            } else if matches!(name, "zip" | "join" | "left_join") {
                back.extend(if table { each(given, Reach::copied) } else { given });
            }
        }
        match name {
            // What these give back came out of the function they were given,
            // which answers for whatever it returns.
            "map" | "flat_map" | "scan" => vec![],
            "reduce" => back,
            _ => each(back, self.given_back(e)),
        }
    }

    // ── statements ─────────────────────────────────────────────────────

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let { name, value, .. } => {
                let from = self.value(value, None);
                let calls = self.callable(value);
                self.bind(name, Local { from, calls });
            }
            StmtKind::LetPattern { pattern, value } => {
                let from = self.value(value, None);
                let ty = self.type_of(value);
                self.pattern(pattern, &ty, &from);
            }
            StmtKind::LetPair { first, second, value, .. } => {
                self.place(value);
                self.bind(first, Local::default());
                self.bind(second, Local::default());
            }
            StmtKind::Assign { target, value } => self.assign(target, value),
            StmtKind::Fn(f) => {
                let first = self.slots_for(f.sig.pos, f.sig.params.len());
                self.bind(&f.sig.name, Local { calls: Seen::Here(first), ..Local::default() });
                self.function(f.sig.pos, &f.sig.params, &f.body);
            }
            StmtKind::Layer(l) => {
                let first = self.slots_for(s.pos, l.params.len());
                self.within(|w| {
                    w.params(first, &l.params);
                    w.declare(&l.state);
                    l.state.iter().for_each(|s| w.stmt(s));
                    l.ops.iter().for_each(|op| w.function(op.sig.pos, &op.sig.params, &op.body));
                });
            }
            StmtKind::Module { name, body } => self.in_derived(name, s.pos, |w| {
                let id = w.c.derived_id(name);
                let own = w.derived.get(&id).cloned().unwrap_or_default();
                w.scopes.push(own.into_iter().map(|(n, calls)| (n, Local { from: vec![], calls })).collect());
                body.iter().for_each(|s| w.stmt(s));
                w.scopes.pop();
            }),
            StmtKind::If { cond, then, other } => {
                self.place(cond);
                for b in std::iter::once(then).chain(other) {
                    self.nested(b);
                }
            }
            StmtKind::For { target, iter, body } => {
                let from = self.place(iter);
                let over = present(&widen(&present(&self.type_of(iter))));
                let (reach, elem): (fn(Reach) -> Reach, Ty) = match &*over {
                    Type::Table(x) => (Reach::copied, x.clone()),
                    Type::List(x) | Type::Stream(x) | Type::Set(x) | Type::Col(x) | Type::Map(x, _) => {
                        (Reach::element, x.clone())
                    }
                    _ => (Reach::element, over.clone()),
                };
                self.within(|w| {
                    w.pattern(target, &elem, &each(from, reach));
                    w.declare(body);
                    body.iter().for_each(|s| w.stmt(s));
                });
            }
            StmtKind::While { cond, body } => {
                self.place(cond);
                self.nested(body);
            }
            StmtKind::Return(Some(v)) => self.keep(v, None),
            StmtKind::Yield(v) => self.keep(v, None),
            StmtKind::Before(b) => self.hooks.push((true, b.clone())),
            StmtKind::After(b) => self.hooks.push((false, b.clone())),
            StmtKind::Test { cases, body, .. } => {
                let hooks = std::mem::take(&mut self.hooks);
                self.within(|w| {
                    if let Some((target, cases)) = cases {
                        w.place(cases);
                        target.names().into_iter().for_each(|n| w.bind(n, Local::default()));
                    }
                    let around = |before: bool| hooks.iter().filter(move |(b, _)| *b == before).flat_map(|(_, b)| b);
                    let all: Vec<Stmt> = around(true).chain(body).chain(around(false)).cloned().collect();
                    w.declare(&all);
                    all.iter().for_each(|s| w.stmt(s));
                });
                self.hooks = hooks;
            }
            StmtKind::Assert(e) | StmtKind::Expr(e) => {
                self.place(e);
            }
            StmtKind::AssertFails(b) => self.nested(b),
            _ => {}
        }
    }

    fn nested(&mut self, body: &[Stmt]) {
        self.within(|w| {
            w.declare(body);
            body.iter().for_each(|s| w.stmt(s));
        });
    }

    fn assign(&mut self, target: &Expr, value: &Expr) {
        let mut copies = false;
        match &target.kind {
            ExprKind::Attr(obj, name) => {
                let from = field(self.place(obj), name);
                copies = matches!(*present(&self.type_of(obj)), Type::Table(_));
                self.does(&from, Does::Now(SET.into()), target.into(), None);
            }
            ExprKind::Index(obj, index) => {
                self.place(index);
                let from = self.place(obj);
                let of = present(&self.type_of(obj));
                copies = matches!(*of, Type::Table(_) | Type::Col(_));
                // A key that is new to a map makes it longer.
                let bits = if matches!(*of, Type::Map(..)) { SET | GROW } else { SET };
                self.does(&from, Does::Now(bits.into()), target.into(), None);
            }
            ExprKind::Name(name) => {
                let found = self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name.as_str()));
                found.into_iter().for_each(|l| l.calls = Seen::No);
            }
            _ => {}
        }
        let from = self.value(value, None);
        let from = if copies { each(from, Reach::copied) } else { from };
        self.does(&from, Does::Now(KEEP.into()), value.into(), None);
    }
}

/// Every method that changes its receiver has a signature to match.
#[cfg(test)]
#[test]
fn changes_are_real_methods() {
    for (key, name) in CHANGES {
        assert!(crate::signatures::by_name(name).any(|s| s.key == key), "{key}.{name}");
    }
}
