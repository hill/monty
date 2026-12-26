//! What tests and assignments prove about a name whose value may be missing.

use crate::algebra::widen;
use crate::checker::{Binding, Checker, Scope};
use crate::types::*;
use monty_syntax::ast::*;
use std::rc::Rc;

/// Narrowed names, by the depth of the scope that holds each.
pub(crate) type Narrowed = Vec<(usize, Name, Binding)>;

/// The names along `r.tax.amount`, root first.
pub(crate) fn access_path(e: &Expr) -> Option<Vec<&str>> {
    match &e.kind {
        ExprKind::Name(n) => Some(vec![n]),
        ExprKind::Attr(x, name) => {
            let mut path = access_path(x)?;
            path.push(name);
            Some(path)
        }
        _ => None,
    }
}

impl Checker {
    /// What a condition proves about an optional, as the bindings its two
    /// branches run under. `r.tax != missing` narrows the field, which rebinds
    /// `r` to a record whose tax is present.
    pub(crate) fn narrowing(&mut self, cond: &Expr) -> (Scope, Scope) {
        match &cond.kind {
            ExprKind::Unary(UnOp::Not, x) => {
                let (yes, no) = self.narrowing(x);
                (no, yes)
            }
            // The right side is only asked once the left one has answered, so
            // it builds on what that proved.
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let is_and = *op == BinOp::And;
                let mut kept = self.w.survived.get(&cond.id).cloned().unwrap_or_else(|| {
                    let (yes, no) = self.narrowing(a);
                    if is_and { yes } else { no }
                });
                let (yes, no) = self.in_scope(kept.clone(), |c| c.narrowing(b));
                kept.extend(if is_and { yes } else { no });
                if is_and { (kept, Scope::default()) } else { (Scope::default(), kept) }
            }
            ExprKind::Binary(op @ (BinOp::Eq | BinOp::Ne), a, b) => {
                let path = match (&a.kind, &b.kind) {
                    (_, ExprKind::Missing) => access_path(a),
                    (ExprKind::Missing, _) => access_path(b),
                    _ => None,
                };
                let Some([root, fields @ ..]) = path.as_deref() else { return Default::default() };
                let Some(binding) = self.lookup(root) else { return Default::default() };
                let under = |present: bool| {
                    let ty = self.narrow_path(&binding.ty, fields, present)?;
                    let declared = Some(binding.declared.clone().unwrap_or_else(|| binding.ty.clone()));
                    Some(Scope::from_iter([(Name::from(*root), Binding { ty, declared, ..binding.clone() })]))
                };
                let (Some(present), Some(absent)) = (under(true), under(false)) else {
                    return Default::default();
                };
                self.proves(root);
                if *op == BinOp::Eq { (absent, present) } else { (present, absent) }
            }
            _ => Default::default(),
        }
    }

    /// A table or a column after a mask, without the optionals the mask rules
    /// out. `t[t.mass != missing]` has a mass in every row. The rows are new,
    /// so nobody else can put a missing value back into them.
    pub(crate) fn picked(&mut self, node: &Expr, whole: &Ty, obj: &Expr, mask: &Expr) -> Ty {
        let Some(at) = access_path(obj) else { return whole.clone() };
        self.w.before.insert(node.id, whole.clone());
        self.present(whole, mask, &at)
    }

    /// The same for the rows or values a `filter` keeps. A list shares its
    /// records with whoever else holds them, so only its bare values count.
    pub(crate) fn sifted(&mut self, node: &Expr, whole: &Ty, args: &Args) -> Ty {
        let Some(ExprKind::Fn(f)) = args.positional.first().map(|a| &a.kind) else { return whole.clone() };
        let [Param { name, .. }] = &f.params[..] else { return whole.clone() };
        let [Stmt { kind: StmtKind::Return(Some(test)), .. }] = &f.body[..] else { return whole.clone() };
        self.w.before.insert(node.id, whole.clone());
        self.present(whole, test, &[name])
    }

    fn present(&self, whole: &Ty, test: &Expr, at: &[&str]) -> Ty {
        let path = match &test.kind {
            ExprKind::Binary(BinOp::And, a, b) => {
                let whole = self.present(whole, a, at);
                return self.present(&whole, b, at);
            }
            ExprKind::Binary(BinOp::Ne, a, b) => match (&a.kind, &b.kind) {
                (_, ExprKind::Missing) => access_path(a),
                (ExprKind::Missing, _) => access_path(b),
                _ => None,
            },
            _ => None,
        };
        let Some(rest) = path.as_deref().and_then(|p| p.strip_prefix(at)) else { return whole.clone() };
        let kept = |x: &Ty| self.narrow_path(x, rest, true);
        let narrowed = match (&**whole, rest) {
            (Type::Table(x), [_]) => kept(x).map(Type::Table),
            (Type::Col(x), []) => kept(x).map(Type::Col),
            (Type::List(x), []) => kept(x).map(Type::List),
            _ => None,
        };
        narrowed.map_or_else(|| whole.clone(), Rc::new)
    }

    /// A type once the optional at the end of a field path is known to be
    /// there, or known not to be. None when the path ends at no optional.
    fn narrow_path(&self, t: &Ty, fields: &[&str], present: bool) -> Option<Ty> {
        self.at_path(t, fields, &|t| match &**t {
            Type::Opt(inner) => Some(if present { inner.clone() } else { Rc::new(Type::Missing) }),
            _ => None,
        })
    }

    /// The type with `change` made to the end of a field path.
    fn at_path(&self, t: &Ty, fields: &[&str], change: &dyn Fn(&Ty) -> Option<Ty>) -> Option<Ty> {
        let t = self.resolve(t);
        let [first, rest @ ..] = fields else { return change(&t) };
        let Type::Record(r) = &*t else { return None };
        let at = r.fields.iter().position(|f| &*f.name == *first)?;
        let mut fields = r.fields.clone();
        fields[at].ty = self.at_path(&fields[at].ty, rest, change)?;
        Some(Rc::new(Type::Record(RecordType { fields })))
    }

    /// The type a path was declared with, where a test has narrowed its root.
    pub(crate) fn declared(&self, node: &Expr) -> Option<Ty> {
        let path = access_path(node)?;
        let mut t = self.lookup(path[0])?.declared.clone()?;
        for name in &path[1..] {
            let Type::Record(r) = &*widen(&self.resolve(&t)) else { return None };
            t = r.get(name)?.ty.clone();
        }
        Some(t)
    }

    /// The type a narrowed record has for anything that keeps it. A proof about
    /// one of its fields belongs to the name that was tested, and whoever else
    /// holds the record would not hear of it ending.
    pub(crate) fn given_away(&self, node: &Expr) -> Option<Ty> {
        let t = self.resolve(&self.declared(node)?);
        let whole = if let Type::Opt(inner) = &*t { self.resolve(inner) } else { t };
        (matches!(*whole, Type::Record(_)) && matches!(*self.resolve(&self.type_at(node)), Type::Record(_))).then_some(whole)
    }

    /// The type an assignment to a name or a field is judged against. A value
    /// that only fits the declared one puts an end to what was proved.
    pub(crate) fn assignable_slot(&mut self, target: &Expr, value: &Expr, have: &Ty, now: &Ty) -> Ty {
        let Some(declared) = self.declared(target) else { return now.clone() };
        let mark = self.w.subst.mark();
        let fits = self.fits(value, have, now);
        self.w.subst.rollback(mark);
        if fits {
            return now.clone();
        }
        let path = access_path(target).expect("a declared target has a path");
        for i in (0..self.scopes.len()).rev() {
            let Some(b) = self.scopes[i].get(path[0]).cloned() else { continue };
            let Some(whole) = b.declared.clone() else { break };
            let ty = self.at_path(&b.ty, &path[1..], &|_| Some(declared.clone())).unwrap_or(whole);
            if let Some(slot) = self.scopes[i].get_mut(path[0]) {
                slot.ty = ty;
            }
        }
        declared
    }

    /// Notes that a name holds something after an assignment that proves it.
    pub(crate) fn assigned(&mut self, name: &str, have: &Ty) {
        let Some(b) = self.lookup(name).cloned() else { return };
        let have = self.resolve(have);
        let slot = self.resolve(&b.ty);
        let Type::Opt(inner) = &*slot else { return };
        if matches!(*have, Type::Opt(_) | Type::Missing | Type::Var(_)) || matches!(*self.resolve(inner), Type::Var(_)) {
            return;
        }
        let declared = Some(b.declared.clone().unwrap_or_else(|| b.ty.clone()));
        self.declare(name, Binding { ty: inner.clone(), declared, ..b });
        self.proves(name);
    }

    fn narrowed(&self) -> Narrowed {
        let held = self.scopes.iter().enumerate().flat_map(|(i, s)| s.iter().map(move |(n, b)| (i, n, b)));
        held.filter(|(.., b)| b.declared.is_some()).map(|(i, n, b)| (i, n.clone(), b.clone())).collect()
    }

    /// Puts bindings in place, and gives back the ones that differed.
    pub(crate) fn put_back(&mut self, held: Narrowed) -> Narrowed {
        let mut changed = Vec::new();
        for (i, name, b) in held {
            let Some(slot) = self.scopes.get_mut(i).and_then(|s| s.get_mut(&name)) else { continue };
            if slot.ty != b.ty {
                changed.push((i, name, std::mem::replace(slot, b)));
            }
        }
        changed
    }

    /// Leaves each name with only what it and the end of a branch agree on.
    pub(crate) fn lose(&mut self, lost: Narrowed) {
        for (i, name, b) in lost {
            let Some(now) = self.scopes.get(i).and_then(|s| s.get(&name)).map(|s| s.ty.clone()) else { continue };
            let ty = b.declared.as_ref().map_or_else(|| b.ty.clone(), |d| self.common(&now, &b.ty, d));
            if let Some(slot) = self.scopes[i].get_mut(&name) {
                slot.ty = ty;
            }
        }
    }

    /// What two narrowings of one declared type both prove.
    fn common(&self, a: &Ty, b: &Ty, declared: &Ty) -> Ty {
        let (a, b, declared) = (self.resolve(a), self.resolve(b), self.resolve(declared));
        if a == b {
            return a;
        }
        let whole = if let Type::Opt(inner) = &*declared { self.resolve(inner) } else { declared.clone() };
        let (Type::Record(x), Type::Record(y), Type::Record(d)) = (&*a, &*b, &*whole) else { return declared };
        let mut fields = d.fields.clone();
        for f in &mut fields {
            if let (Some(x), Some(y)) = (x.get(&f.name), y.get(&f.name)) {
                f.ty = self.common(&x.ty, &y.ty, &f.ty);
            }
        }
        Rc::new(Type::Record(RecordType { fields }))
    }

    /// Checks one of several alternatives. What it disproved comes back, and
    /// does not touch the alternatives beside it.
    pub(crate) fn apart<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (R, Narrowed) {
        let before = self.narrowed();
        let out = f(self);
        (out, self.put_back(before))
    }

    /// Checks a branch, and gives back what is known at the end of it about
    /// names from outside, and what it disproved.
    pub(crate) fn branch(&mut self, scope: Scope, body: &[Stmt]) -> (Scope, Narrowed) {
        self.apart(|c| {
            c.scopes.push(scope);
            c.stmts(body);
            let mut end = c.scopes.pop().unwrap_or_default();
            end.retain(|name, b| {
                b.declared.is_some() && c.lookup(name).is_some_and(|o| (o.line, o.col) == (b.line, b.col))
            });
            end
        })
    }

    /// Checks the body of a loop. An assignment further down can reach the top
    /// again, so when one disproves something the body is read once more
    /// without it.
    pub(crate) fn looped(&mut self, body: impl Fn(&mut Self)) {
        loop {
            let out = &self.w.out;
            let said = (out.diags.len(), out.occs.len(), out.holes.len());
            let mark = self.w.subst.mark();
            let ((), lost) = self.apart(&body);
            if lost.is_empty() {
                return;
            }
            self.lose(lost);
            let out = &mut self.w.out;
            out.diags.truncate(said.0);
            out.occs.truncate(said.1);
            out.holes.truncate(said.2);
            self.w.subst.rollback(mark);
        }
    }
}
