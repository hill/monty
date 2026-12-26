//! Operations over types: widening, unification, substitution and printing.

use crate::pred::label;
use crate::print::literal;
use crate::types::*;
use monty_syntax::ast::{Expr, ExprKind, Lit};
use rustc_hash::FxHashMap;
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static NEXT_VAR: Cell<u32> = const { Cell::new(0) };
}

/// A variable no other type mentions. The count is shared by every checker on
/// the thread, because a module's leftover variables travel into its users.
pub fn fresh_id() -> u32 {
    NEXT_VAR.with(|n| {
        n.set(n.get() + 1);
        n.get()
    })
}

pub fn var() -> Ty {
    Rc::new(Type::Var(fresh_id()))
}
pub fn num() -> Ty {
    Rc::new(Type::Num)
}
pub fn text() -> Ty {
    Rc::new(Type::Str)
}
pub fn boolean() -> Ty {
    Rc::new(Type::Bool)
}
pub fn dur() -> Ty {
    Rc::new(Type::Dur)
}
pub fn nil() -> Ty {
    Rc::new(Type::Nil)
}
pub fn json() -> Ty {
    Rc::new(Type::Json)
}
pub fn opaque(name: &str) -> Ty {
    Rc::new(Type::Opaque(name.into()))
}
pub fn list(t: Ty) -> Ty {
    Rc::new(Type::List(t))
}
pub fn opt(t: Ty) -> Ty {
    Rc::new(Type::Opt(t))
}
pub fn dist(t: Ty) -> Ty {
    Rc::new(Type::Dist(t))
}
pub fn stream(t: Ty) -> Ty {
    Rc::new(Type::Stream(t))
}
pub fn record(fields: Vec<(Name, Ty)>) -> Ty {
    let fields = fields.into_iter().map(|(name, ty)| Field { name, ty, default: None }).collect();
    Rc::new(Type::Record(RecordType { fields }))
}
pub fn function(params: Vec<Ty>, ret: Ty) -> Ty {
    Rc::new(Type::Fn(FnType {
        params,
        ret,
        tyvars: vec![],
        ordered: vec![],
        written: vec![],
        nums: vec![],
        numeric: vec![],
        meta: FnMeta::default(),
        needs: vec![],
    }))
}

impl FnType {
    pub fn required(&self) -> usize {
        self.meta.required.unwrap_or(self.params.len())
    }
}

/// A number, with a unit or without one.
pub fn numeric(t: &Ty) -> bool {
    matches!(**t, Type::Num | Type::Quantity(_))
}

fn unit_name(u: &Unit) -> String {
    match u {
        Unit::Name(n) => n.to_string(),
        Unit::Open(t) => match &**t {
            Type::Param(n, _) => n.to_string(),
            Type::Var(id) => format!("?{id}"),
            _ => String::new(),
        },
    }
}

/// The number type with these factors multiplied out. Factors that cancel
/// leave a plain num.
pub fn quantity(factors: impl IntoIterator<Item = (Unit, i32)>) -> Ty {
    let mut out: Vec<(Unit, i32)> = Vec::new();
    for (unit, power) in factors {
        match out.iter_mut().find(|(u, _)| *u == unit) {
            Some(slot) => slot.1 += power,
            None => out.push((unit, power)),
        }
    }
    out.retain(|(_, power)| *power != 0);
    out.sort_by_cached_key(|(u, _)| unit_name(u));
    if out.is_empty() { num() } else { Rc::new(Type::Quantity(out)) }
}

fn factors(t: &Ty) -> &[(Unit, i32)] {
    if let Type::Quantity(fs) = &**t { fs } else { &[] }
}

/// The type of `a * b`, or of `a / b` when the power is -1.
pub fn multiply(a: &Ty, b: &Ty, power: i32) -> Ty {
    let under = factors(b).iter().map(|(u, p)| (u.clone(), p * power));
    quantity(factors(a).iter().cloned().chain(under))
}

/// The type of `a ** power`, unless a unit would be left with a fraction.
pub fn raise(a: &Ty, power: f64) -> Option<Ty> {
    let raised = factors(a).iter().map(|(u, p)| {
        let p = f64::from(*p) * power;
        (p.fract() == 0.0 && p.abs() < 100.0).then(|| (u.clone(), p as i32))
    });
    Some(quantity(raised.collect::<Option<Vec<_>>>()?))
}

/// The same type with every unit taken off, which is all a running program
/// knows of it.
pub fn erase(t: &Ty) -> Ty {
    match &**t {
        Type::Quantity(_) => num(),
        Type::Rec(knot, args) => Rc::new(Type::Rec(knot.erased(), args.iter().map(erase).collect())),
        _ => map_inner(t, &mut erase),
    }
}

/// One step into a type that holds itself, and any other type as it is.
pub fn open(t: &Ty) -> Ty {
    let Type::Rec(knot, args) = &**t else { return t.clone() };
    match knot.body() {
        None => var(),
        Some(body) if args.is_empty() => open(&body),
        Some(body) => open(&substitute(&body, &knot.vars.iter().cloned().zip(args.iter().cloned()).collect())),
    }
}

/// The part of an identity a reader wrote. A module's key ends in `::`.
pub fn short(name: &str) -> &str {
    name.rsplit_once("::").map_or(name, |(_, n)| n)
}

fn literal_base(lit: &Lit) -> Ty {
    match lit {
        Lit::Num(_) => num(),
        Lit::Str(_) => text(),
        Lit::Bool(_) => boolean(),
        Lit::Dur(_) => dur(),
    }
}

/// The base a schema type narrows. A constraint, a union and a literal all
/// read as their underlying primitive in an ordinary expression.
pub fn widen(t: &Ty) -> Ty {
    match &**t {
        Type::Refined(r) => widen(&r.base),
        Type::Lit(l) => literal_base(l),
        Type::Union(ls) => literal_base(&ls[0]),
        Type::Rec(..) => widen(&open(t)),
        _ => t.clone(),
    }
}

/// A type with every literal, choice and constraint in it gone. One that
/// holds itself stays closed, since opening it would never end.
pub fn widen_all(t: &Ty) -> Ty {
    if matches!(**t, Type::Rec(..)) {
        return t.clone();
    }
    map_inner(&widen(t), &mut |x| widen_all(x))
}

/// A type with every constraint in it gone, and its literals and choices left.
fn unruled(t: &Ty) -> Ty {
    let t = if let Type::Refined(r) = &**t { &r.base } else { t };
    map_inner(t, &mut |x| unruled(x))
}

/// Rebuilds a type with `f` applied to each type it holds, or gives back the
/// same one when nothing changed.
pub fn map_inner(t: &Ty, f: &mut dyn FnMut(&Ty) -> Ty) -> Ty {
    let one = |x: &Ty, f: &mut dyn FnMut(&Ty) -> Ty, make: fn(Ty) -> Type| {
        let y = f(x);
        if Rc::ptr_eq(x, &y) { t.clone() } else { Rc::new(make(y)) }
    };
    match &**t {
        Type::Quantity(fs) => {
            let mut out = Vec::new();
            for (unit, power) in fs {
                let Unit::Open(x) = unit else {
                    out.push((unit.clone(), *power));
                    continue;
                };
                let y = f(x);
                if numeric(&y) {
                    out.extend(factors(&y).iter().map(|(u, p)| (u.clone(), p * power)));
                } else {
                    out.push((Unit::Open(y), *power));
                }
            }
            if out == *fs { t.clone() } else { quantity(out) }
        }
        Type::List(x) => one(x, f, Type::List),
        Type::Stream(x) => one(x, f, Type::Stream),
        Type::Set(x) => one(x, f, Type::Set),
        Type::Dist(x) => one(x, f, Type::Dist),
        Type::Opt(x) => one(x, f, Type::Opt),
        Type::Table(x) => one(x, f, Type::Table),
        Type::Col(x) => one(x, f, Type::Col),
        Type::Map(k, v) => {
            let (a, b) = (f(k), f(v));
            if Rc::ptr_eq(k, &a) && Rc::ptr_eq(v, &b) { t.clone() } else { Rc::new(Type::Map(a, b)) }
        }
        Type::Tuple(parts) => {
            let new: Vec<Ty> = parts.iter().map(&mut *f).collect();
            if same(parts, &new) { t.clone() } else { Rc::new(Type::Tuple(new)) }
        }
        Type::Rec(knot, args) => {
            let new: Vec<Ty> = args.iter().map(&mut *f).collect();
            if same(args, &new) { t.clone() } else { Rc::new(Type::Rec(knot.clone(), new)) }
        }
        Type::Fn(ft) => {
            let params: Vec<Ty> = ft.params.iter().map(&mut *f).collect();
            let ret = f(&ft.ret);
            if same(&ft.params, &params) && Rc::ptr_eq(&ft.ret, &ret) {
                return t.clone();
            }
            Rc::new(Type::Fn(FnType { params, ret, ..ft.clone() }))
        }
        Type::Record(r) => {
            let new: Vec<Ty> = r.fields.iter().map(|x| f(&x.ty)).collect();
            if r.fields.iter().zip(&new).all(|(a, b)| Rc::ptr_eq(&a.ty, b)) {
                return t.clone();
            }
            let fields = r.fields.iter().zip(new).map(|(x, ty)| Field { ty, ..x.clone() }).collect();
            Rc::new(Type::Record(RecordType { fields }))
        }
        Type::Refined(r) => {
            let base = f(&r.base);
            if Rc::ptr_eq(&base, &r.base) {
                return t.clone();
            }
            Rc::new(Type::Refined(Rc::new(Refinement { base, pred: r.pred.clone() })))
        }
        _ => t.clone(),
    }
}

fn same(a: &[Ty], b: &[Ty]) -> bool {
    a.iter().zip(b).all(|(x, y)| Rc::ptr_eq(x, y))
}

pub(crate) fn any_inner(t: &Ty, f: &mut dyn FnMut(&Ty) -> bool) -> bool {
    match &**t {
        Type::Quantity(fs) => fs.iter().any(|(u, _)| matches!(u, Unit::Open(x) if f(x))),
        Type::List(x) | Type::Stream(x) | Type::Set(x) | Type::Dist(x) | Type::Opt(x) | Type::Table(x)
        | Type::Col(x) => f(x),
        Type::Map(k, v) => f(k) || f(v),
        Type::Tuple(parts) | Type::Rec(_, parts) => parts.iter().any(f),
        Type::Fn(ft) => ft.params.iter().any(&mut *f) || f(&ft.ret),
        Type::Record(r) => r.fields.iter().any(|x| f(&x.ty)),
        Type::Refined(r) => f(&r.base),
        _ => false,
    }
}

/// Whether a declared type parameter sits anywhere inside. One standing for a
/// unit does not count, since a running value has no unit to be wrong about.
pub fn contains_param(t: &Ty) -> bool {
    match &**t {
        Type::Param(..) => true,
        Type::Quantity(_) => false,
        _ => any_inner(t, &mut contains_param),
    }
}

/// What each parameter of a generic declaration stands for in `t`, or None
/// when `t` is not made from it.
pub(crate) fn instance(declared: &Ty, vars: &[Name], t: &Ty) -> Option<FxHashMap<Name, Ty>> {
    fn gather(d: &Ty, vars: &[Name], t: &Ty, found: &mut FxHashMap<Name, Ty>) {
        let mut both = |x: &Ty, y: &Ty| gather(x, vars, y, found);
        match (&**d, &**t) {
            (Type::Param(name, _), _) if vars.contains(name) => {
                found.entry(name.clone()).or_insert_with(|| t.clone());
            }
            // A bare `num[U]` says what U is. Any other unit made with it is
            // checked against that afterwards.
            (Type::Quantity(fs), Type::Num | Type::Quantity(_)) => {
                if let [(Unit::Open(x), 1)] = &fs[..] {
                    both(x, t);
                }
            }
            (Type::List(x), Type::List(y))
            | (Type::Stream(x), Type::Stream(y))
            | (Type::Set(x), Type::Set(y))
            | (Type::Dist(x), Type::Dist(y))
            | (Type::Opt(x), Type::Opt(y))
            | (Type::Table(x), Type::Table(y))
            | (Type::Col(x), Type::Col(y)) => both(x, y),
            (Type::Map(k, v), Type::Map(l, w)) => {
                both(k, l);
                both(v, w);
            }
            (Type::Tuple(x), Type::Tuple(y)) => x.iter().zip(y).for_each(|(x, y)| both(x, y)),
            (Type::Record(x), Type::Record(y)) => {
                for f in &x.fields {
                    if let Some(g) = y.get(&f.name) {
                        both(&f.ty, &g.ty);
                    }
                }
            }
            _ => {}
        }
    }
    let mut found = FxHashMap::default();
    gather(declared, vars, t, &mut found);
    (found.len() == vars.len() && substitute(declared, &found) == *t).then_some(found)
}

/// Replaces type parameters by name.
pub fn substitute(t: &Ty, mapping: &FxHashMap<Name, Ty>) -> Ty {
    match &**t {
        Type::Param(name, _) => mapping.get(name).unwrap_or(t).clone(),
        // A function quantifies over its own type parameters, so a name it
        // declares shadows the same name from outside.
        Type::Fn(ft) if ft.tyvars.iter().any(|v| mapping.contains_key(v)) => {
            let inner = mapping.iter().filter(|(k, _)| !ft.tyvars.contains(k));
            let inner = inner.map(|(k, v)| (k.clone(), v.clone())).collect();
            map_inner(t, &mut |x| substitute(x, &inner))
        }
        _ => map_inner(t, &mut |x| substitute(x, mapping)),
    }
}

/// The types `<` accepts, which is what sorting, `min` and a map key need. An
/// open variable passes, and is judged wherever it is pinned down.
pub fn orderable(t: &Ty) -> bool {
    match &**t {
        Type::Num | Type::Quantity(_) | Type::Str | Type::Dur | Type::Var(_) => true,
        Type::Param(_, ordered) => *ordered,
        Type::Tuple(parts) => parts.iter().all(orderable),
        Type::Refined(_) | Type::Lit(_) | Type::Union(_) => orderable(&widen(t)),
        _ => false,
    }
}

/// Whether values can be told apart by a map, a set or a grouping. A truth
/// value has no order and is still one of two things.
pub fn groupable(t: &Ty) -> bool {
    match &**t {
        Type::Bool => true,
        Type::Tuple(parts) => parts.iter().all(groupable),
        _ => orderable(t),
    }
}

/// The keys `sort(by:)` takes. A list in order of a truth value has the false
/// ones first, though `<` between two of them is a mistake.
pub fn sortable(t: &Ty) -> bool {
    match &**t {
        Type::Bool => true,
        Type::Tuple(parts) => parts.iter().all(sortable),
        Type::Refined(_) | Type::Lit(_) | Type::Union(_) => sortable(&widen(t)),
        _ => orderable(t),
    }
}

/// `&` over two record types. A shared field must agree, or refine one base,
/// in which case both constraints apply.
pub fn merge_records(left: &Ty, right: &Ty, pretty: &dyn Fn(&Ty) -> String) -> Result<Ty, String> {
    let (Type::Record(l), Type::Record(r)) = (&*open(left), &*open(right)) else {
        return Err(format!("& composes records, got {} and {}", pretty(left), pretty(right)));
    };
    let mut fields = l.fields.clone();
    for rf in &r.fields {
        let Some(lf) = fields.iter_mut().find(|f| f.name == rf.name) else {
            fields.push(rf.clone());
            continue;
        };
        if lf.ty != rf.ty {
            lf.ty = combine(&lf.ty, &rf.ty).ok_or_else(|| {
                let (a, b) = (pretty(&lf.ty), pretty(&rf.ty));
                format!("field '{}' is {a} on one side of & and {b} on the other", rf.name)
            })?;
        }
        if rf.default.is_some() {
            lf.default = rf.default.clone();
        }
    }
    Ok(Rc::new(Type::Record(RecordType { fields })))
}

fn combine(a: &Ty, b: &Ty) -> Option<Ty> {
    let base = widen(a);
    if base != widen(b) {
        return None;
    }
    let pred = match (&**a, &**b) {
        (Type::Refined(x), Type::Refined(y)) => {
            let kind = ExprKind::Binary(
                monty_syntax::ast::BinOp::And,
                Box::new((*x.pred).clone()),
                Box::new((*y.pred).clone()),
            );
            Rc::new(Expr { id: x.pred.id, pos: x.pred.pos, kind })
        }
        (Type::Refined(x), _) => x.pred.clone(),
        (_, Type::Refined(y)) => y.pred.clone(),
        _ => return None,
    };
    Some(Rc::new(Type::Refined(Rc::new(Refinement { base, pred }))))
}

/// What each unification variable stands for. A variable is bound once, so
/// undoing a trial is forgetting the bindings made since it began.
#[derive(Default)]
pub struct Subst {
    bound: FxHashMap<u32, Ty>,
    trail: Vec<u32>,
    /// The pairs being compared around the present one, where a side holds
    /// itself. Meeting one again on the way down settles it, because whatever
    /// could tell the two apart is found before then.
    around: Vec<(Ty, Ty)>,
    /// Set while a value is only being lent.
    lending: bool,
}

impl Subst {
    pub fn mark(&self) -> usize {
        self.trail.len()
    }

    pub fn rollback(&mut self, mark: usize) {
        for id in self.trail.drain(mark..) {
            self.bound.remove(&id);
        }
    }

    pub fn bind(&mut self, id: u32, t: Ty) {
        self.bound.insert(id, t);
        self.trail.push(id);
    }

    pub fn is_bound(&self, id: u32) -> bool {
        self.bound.contains_key(&id)
    }

    /// The type with its outermost shape in sight, and its insides alone.
    pub fn head(&self, t: &Ty) -> Ty {
        open(&self.follow(t))
    }

    /// Follows variables at the top of a type.
    fn follow(&self, t: &Ty) -> Ty {
        let mut t = t;
        while let Type::Var(id) = &**t {
            match self.bound.get(id) {
                Some(next) => t = next,
                None => break,
            }
        }
        t.clone()
    }

    /// The type with every variable filled in and its outermost shape in sight.
    pub fn resolve(&self, t: &Ty) -> Ty {
        self.fill(&self.head(t))
    }

    /// The same, where a type that holds itself keeps its name.
    pub fn fill(&self, t: &Ty) -> Ty {
        let t = self.follow(t);
        match &*t {
            // A constraint was written for the base it has.
            Type::Refined(_) => t,
            _ => map_inner(&t, &mut |x| self.fill(x)),
        }
    }

    fn holds(&self, t: &Ty, id: u32) -> bool {
        let t = self.follow(t);
        matches!(*t, Type::Var(v) if v == id) || any_inner(&t, &mut |x| self.holds(x, id))
    }

    /// Binds a variable, unless that would make a type contain itself.
    fn unify(&mut self, id: u32, t: Ty) -> bool {
        if self.holds(&t, id) {
            return false;
        }
        self.bind(id, t);
        true
    }

    /// Whether a `src` value can flow into a `dst` slot. Pins variables down as
    /// it goes, and leaves them alone when the answer is no.
    pub fn assignable(&mut self, src: &Ty, dst: &Ty) -> bool {
        let mark = self.mark();
        let fits = self.flows(src, dst);
        if !fits {
            self.rollback(mark);
        }
        fits
    }

    fn flows(&mut self, src: &Ty, dst: &Ty) -> bool {
        let (src, dst) = (self.follow(src), self.follow(dst));
        match (&*src, &*dst) {
            (Type::Var(a), Type::Var(b)) if a == b => return true,
            (_, Type::Var(id)) => return self.unify(*id, src),
            (Type::Var(id), _) => return self.unify(*id, dst),
            _ => {}
        }
        if Rc::ptr_eq(&src, &dst) || src == dst {
            return true;
        }
        if let (Type::Rec(a, x), Type::Rec(b, y)) = (&*src, &*dst) {
            let mark = self.mark();
            if a == b && x.iter().zip(y).all(|(x, y)| self.invariant(x, y)) {
                return true;
            }
            self.rollback(mark);
        }
        if matches!(*src, Type::Rec(..)) || matches!(*dst, Type::Rec(..)) {
            return self.once(src, dst, Self::flows);
        }
        match (&*src, &*dst) {
            (Type::Opt(a), Type::Opt(b)) => self.assignable(a, b),
            (Type::Missing, Type::Opt(_)) => true,
            (_, Type::Opt(b)) => self.assignable(&src, b),
            (_, Type::Refined(_)) => false,
            (Type::Refined(r), _) => self.assignable(&r.base, &dst),
            _ if numeric(&src) && numeric(&dst) => self.same_unit(&src, &dst),
            (Type::Lit(_), Type::Lit(_)) => false,
            (Type::Lit(l), Type::Union(ls)) => ls.contains(l),
            (Type::Union(a), Type::Union(b)) => a.iter().all(|m| b.contains(m)),
            (Type::Lit(_) | Type::Union(_), _) => self.assignable(&widen(&src), &dst),
            (Type::Opaque(a), Type::Opaque(b)) => supertype(a) == Some(b),
            // A known number is a distribution with nothing uncertain in it.
            (_, Type::Dist(b)) if numeric(&src) => self.assignable(&src, b),
            (Type::Stream(a), Type::Stream(b)) | (Type::Dist(a), Type::Dist(b)) | (Type::Col(a), Type::Col(b)) => {
                self.assignable(a, b)
            }
            (Type::List(a), Type::List(b)) | (Type::Set(a), Type::Set(b)) | (Type::Table(a), Type::Table(b)) => {
                self.invariant(a, b)
            }
            (Type::Map(k, v), Type::Map(l, w)) => self.invariant(k, l) && self.invariant(v, w),
            (Type::Record(a), Type::Record(b)) => {
                b.fields.iter().all(|want| a.get(&want.name).is_some_and(|have| self.invariant(&have.ty, &want.ty)))
            }
            (Type::Tuple(a), Type::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| self.assignable(x, y))
            }
            // Parameters go the other way. A function may accept more than the
            // slot will ever send it, and no less.
            (Type::Fn(a), Type::Fn(b)) => {
                a.params.len() == b.params.len()
                    && a.params.iter().zip(&b.params).all(|(x, y)| self.assignable(y, x))
                    && self.assignable(&a.ret, &b.ret)
            }
            _ => false,
        }
    }

    /// Compares the bodies of two types, unless that is already under way.
    fn once(&mut self, a: Ty, b: Ty, compare: fn(&mut Self, &Ty, &Ty) -> bool) -> bool {
        let (left, right) = (open(&a), open(&b));
        let pair = (a, b);
        if self.around.contains(&pair) {
            return true;
        }
        self.around.push(pair);
        let same = compare(self, &left, &right);
        self.around.pop();
        same
    }

    /// Whether two number types agree, solving for one open unit if there is
    /// one. `num[U]` against `num[m/s]` says U is m/s.
    fn same_unit(&mut self, src: &Ty, dst: &Ty) -> bool {
        let ratio = multiply(&self.resolve(src), &self.resolve(dst), -1);
        let left = factors(&ratio);
        if left.is_empty() {
            return true;
        }
        for (at, (unit, power)) in left.iter().enumerate() {
            let Unit::Open(t) = unit else { continue };
            if let (Type::Var(id), true) = (&**t, left.iter().all(|(_, p)| p % power == 0)) {
                let rest = left.iter().enumerate().filter(|(i, _)| *i != at);
                self.bind(*id, quantity(rest.map(|(_, (u, p))| (u.clone(), -p / power))));
                return true;
            }
        }
        false
    }

    /// A mutable position has to let values flow both ways.
    fn invariant(&mut self, a: &Ty, b: &Ty) -> bool {
        self.assignable(a, b) && (self.assignable(b, a) || self.lending && self.assignable(b, &unruled(a)))
    }

    /// Whether a value could be lent to a slot of this type, by whoever only
    /// reads it there. A part that can change may then lack a constraint, which
    /// is safe for as long as nothing changes it.
    pub fn lends(&mut self, src: &Ty, dst: &Ty) -> bool {
        self.lending = true;
        let fits = self.assignable(src, dst);
        self.lending = false;
        fits
    }

    /// Whether a value of either type fits the other's slot.
    pub fn agree(&mut self, a: &Ty, b: &Ty) -> bool {
        self.assignable(a, b) || self.assignable(b, a)
    }
}

impl Subst {
    /// Whether two values could be equal. Comparing only reads, so an optional
    /// inside a record or a list may stand beside a plain value.
    pub fn comparable(&mut self, a: &Ty, b: &Ty) -> bool {
        if self.agree(a, b) {
            return true;
        }
        let (a, b) = (self.follow(a), self.follow(b));
        if matches!(*a, Type::Rec(..)) || matches!(*b, Type::Rec(..)) {
            return self.once(a, b, Self::comparable);
        }
        let (a, b) = (widen(&a), widen(&b));
        match (&*a, &*b) {
            (Type::Opt(x), Type::Opt(y)) => self.comparable(x, y),
            (Type::Missing, Type::Opt(_)) | (Type::Opt(_), Type::Missing) => true,
            (Type::Opt(x), _) => self.comparable(x, &b),
            (_, Type::Opt(y)) => self.comparable(&a, y),
            (Type::List(x), Type::List(y)) | (Type::Set(x), Type::Set(y)) | (Type::Table(x), Type::Table(y)) => {
                self.comparable(x, y)
            }
            (Type::Map(k, v), Type::Map(l, w)) => self.comparable(k, l) && self.comparable(v, w),
            (Type::Tuple(x), Type::Tuple(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(x, y)| self.comparable(x, y))
            }
            (Type::Record(x), Type::Record(y)) => {
                x.fields.len() == y.fields.len()
                    && x.fields.iter().all(|f| y.get(&f.name).is_some_and(|g| self.comparable(&f.ty, &g.ty)))
            }
            _ => a == b,
        }
    }
}

pub fn supertype(name: &str) -> Option<&'static str> {
    match name {
        "Region" => Some("Image"),
        "Clip" => Some("Video"),
        _ => None,
    }
}

/// A type as source. `names` finds the name a declaration gave it, so a
/// message says Order and not the whole record.
pub fn pretty(t: &Ty, names: &dyn Fn(&Ty) -> Option<String>) -> String {
    let compound = !matches!(
        **t,
        Type::Num | Type::Str | Type::Bool | Type::Dur | Type::Nil | Type::Missing | Type::View | Type::Json
            | Type::Opaque(_) | Type::Var(_)
    );
    if let Some(name) = if compound { names(t) } else { None } {
        return name;
    }
    let show = |t: &Ty| pretty(t, names);
    // A suffix binds to the whole of what precedes it, and `fn() -> num[]`
    // would otherwise read as the return.
    let atom = |t: &Ty| {
        let s = pretty(t, names);
        if matches!(**t, Type::Fn(_) | Type::Union(_) | Type::Refined(_)) { format!("({s})") } else { s }
    };
    let all = |ts: &[Ty]| ts.iter().map(show).collect::<Vec<_>>().join(", ");
    match &**t {
        Type::Num => "num".into(),
        Type::Quantity(fs) => {
            let (mut over, mut under) = (Vec::new(), String::new());
            for (unit, power) in fs {
                let name = match unit {
                    Unit::Name(n) => n.to_string(),
                    Unit::Open(x) => show(x),
                };
                let raised = if power.abs() == 1 { name } else { format!("{name}^{}", power.abs()) };
                if *power > 0 { over.push(raised) } else { under += &format!("/{raised}") }
            }
            let over = if over.is_empty() { "1".to_string() } else { over.join("*") };
            format!("num[{over}{under}]")
        }
        Type::Str => "str".into(),
        Type::Bool => "bool".into(),
        Type::Dur => "dur".into(),
        Type::Nil => "nil".into(),
        Type::Missing => "missing".into(),
        Type::View => "View".into(),
        Type::Json => "Json".into(),
        Type::Opaque(n) => short(n).into(),
        Type::Param(n, _) => n.to_string(),
        Type::Var(_) => "?".into(),
        Type::List(x) => format!("{}[]", atom(x)),
        // An optional nothing has been assigned to yet.
        Type::Opt(x) if matches!(**x, Type::Var(_)) => "missing".into(),
        Type::Opt(x) => format!("{}?", atom(x)),
        Type::Stream(x) => format!("Stream[{}]", show(x)),
        Type::Set(x) => format!("Set[{}]", show(x)),
        Type::Dist(x) => format!("Dist[{}]", show(x)),
        Type::Table(x) => format!("Table[{}]", show(x)),
        Type::Col(x) => format!("Column[{}]", show(x)),
        Type::Map(k, v) => format!("Map[{}, {}]", show(k), show(v)),
        Type::Tuple(parts) => format!("({})", all(parts)),
        Type::Rec(knot, args) if args.is_empty() => short(&knot.name).into(),
        Type::Rec(knot, args) => format!("{}[{}]", short(&knot.name), all(args)),
        Type::Lit(l) => literal(l),
        // Past three, the ors stop reading as a choice.
        Type::Union(ls) => {
            let shown: Vec<_> = ls.iter().map(literal).collect();
            if ls.len() > 3 {
                format!("{} in [{}]", show(&widen(t)), shown.join(", "))
            } else {
                shown.join(" or ")
            }
        }
        Type::Refined(r) => format!("{} where {}", show(&r.base), label(r, None)),
        Type::Record(r) => {
            let field = |f: &Field| match &f.default {
                Some(d) => format!("{}: {} = {}", f.name, show(&f.ty), literal(d)),
                None => format!("{}: {}", f.name, show(&f.ty)),
            };
            format!("{{{}}}", r.fields.iter().map(field).collect::<Vec<_>>().join(", "))
        }
        Type::Fn(ft) => {
            let param = |(i, p): (usize, &Ty)| match ft.meta.names.get(i) {
                Some(n) if i >= ft.required() => format!("{n}: {} = ...", show(p)),
                Some(n) => format!("{n}: {}", show(p)),
                None => show(p),
            };
            let params: Vec<_> = ft.params.iter().enumerate().map(param).collect();
            let bound = |v: &Name| {
                if ft.ordered.contains(v) {
                    format!("{v}: ord")
                } else if ft.written.contains(v) {
                    format!("{v}: lit")
                } else if ft.nums.contains(v) {
                    format!("{v}: nums")
                } else if ft.numeric.contains(v) {
                    format!("{v}: numeric")
                } else {
                    v.to_string()
                }
            };
            let tyvars = if ft.tyvars.is_empty() {
                String::new()
            } else {
                format!("[{}]", ft.tyvars.iter().map(bound).collect::<Vec<_>>().join(", "))
            };
            let needs = if ft.needs.is_empty() {
                String::new()
            } else {
                format!(" needs {{ {} }}", ft.needs.iter().map(|n| short(n)).collect::<Vec<_>>().join(", "))
            };
            format!("fn{tyvars}({}) -> {}{needs}", params.join(", "), show(&ft.ret))
        }
        Type::Module(m) => format!("module {}", short(&m.name)),
        Type::Service(s) => format!("service {}", short(&s.name)),
        Type::Layer(s) => format!("layer of {}", short(&s.name)),
    }
}
