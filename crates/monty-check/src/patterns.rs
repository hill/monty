//! What a pattern binds, and whether it can match at all.

use crate::beside::alone;
use crate::algebra::{boolean, dur, list, num, numeric, text, var, widen};
use crate::checker::{Checker, Scope};
use crate::print::literal;
use crate::types::*;
use monty_syntax::ast::*;
use std::rc::Rc;

impl Checker {
    /// Declares every name a pattern binds. `narrowed` holds the fields of the
    /// subject itself whose missing case an earlier arm took.
    pub(crate) fn bind_pattern(&mut self, p: &Pattern, t: &Ty, refutable: bool, narrowed: &[String]) {
        let t = self.resolve(t);
        match &p.kind {
            PatternKind::Wild => {}
            PatternKind::Missing => {
                if !matches!(*t, Type::Opt(_) | Type::Var(_) | Type::Missing) {
                    let shown = self.pretty(&t);
                    self.error(p, format!("{shown} can never be missing"));
                }
            }
            PatternKind::Lit(l) => self.lit_pattern(p, &t, l),
            PatternKind::Or(options) => self.or_pattern(p, &t, options, refutable, narrowed),
            PatternKind::Bind(name) => self.bind(name, &t, p.pos.line, p.pos.col),
            PatternKind::Record(fields, rest) => {
                self.record_pattern(p, &t, fields, rest.as_ref(), refutable, narrowed);
            }
            PatternKind::List(items, rest) => {
                let elem = match &*self.subject(&t, refutable) {
                    Type::List(x) => x.clone(),
                    Type::Var(_) => var(),
                    _ => self.no_shape(p, &t, "a list"),
                };
                for sub in items {
                    self.bind_pattern(sub, &elem, refutable, &[]);
                }
                if let Some(rest) = rest {
                    self.bind(&rest.name, &list(elem), rest.pos.line, rest.pos.col);
                }
            }
            PatternKind::Tuple(items) => {
                let parts = match &*self.subject(&t, refutable) {
                    Type::Tuple(parts) if parts.len() == items.len() => parts.clone(),
                    Type::Tuple(parts) => {
                        let shown = self.pretty(&t);
                        let (have, want) = (parts.len(), items.len());
                        self.error(p, format!("{shown} has {have} positions and the pattern names {want}"));
                        items.iter().map(|_| var()).collect()
                    }
                    Type::Var(_) => items.iter().map(|_| var()).collect(),
                    _ => {
                        self.no_shape(p, &t, "a tuple");
                        items.iter().map(|_| var()).collect()
                    }
                };
                for (sub, part) in items.iter().zip(&parts) {
                    self.bind_pattern(sub, part, refutable, &[]);
                }
            }
        }
    }

    fn no_shape(&mut self, p: &Pattern, t: &Ty, what: &str) -> Ty {
        let shown = self.pretty(t);
        self.error(p, format!("cannot destructure {shown} as {what}"))
    }

    /// What a structured pattern is matched against. A refutable one may sit
    /// beside a missing arm, so it sees through the option. An irrefutable one
    /// has to cover every value.
    fn subject(&self, t: &Ty, refutable: bool) -> Ty {
        let t = widen(t);
        match &*t {
            Type::Opt(inner) if refutable => widen(&self.resolve(inner)),
            _ => t,
        }
    }

    fn lit_pattern(&mut self, p: &Pattern, t: &Ty, l: &Lit) {
        let mut base = if let Type::Opt(inner) = &**t { inner.clone() } else { t.clone() };
        while let Type::Refined(r) = &*base.clone() {
            base = r.base.clone();
        }
        let shown = self.pretty(t);
        let listed = match &*base {
            Type::Lit(only) => only == l,
            Type::Union(all) => all.contains(l),
            Type::Var(_) => return,
            _ => {
                let (kind, want) = match l {
                    Lit::Num(_) => ("num", num()),
                    Lit::Str(_) => ("str", text()),
                    Lit::Bool(_) => ("bool", boolean()),
                    Lit::Dur(_) => ("dur", dur()),
                };
                if base != want && !(want == num() && numeric(&base)) {
                    self.error(p, format!("a {kind} literal can never match {shown}"));
                }
                return;
            }
        };
        if !listed {
            self.error(p, format!("{} can never match {shown}", literal(l)));
        }
    }

    fn or_pattern(&mut self, p: &Pattern, t: &Ty, options: &[Pattern], refutable: bool, narrowed: &[String]) {
        let mut bound: Vec<Scope> = Vec::new();
        for option in options {
            self.scopes.push(Scope::default());
            self.bind_pattern(option, t, refutable, narrowed);
            bound.extend(self.scopes.pop());
        }
        let Some((first, others)) = bound.split_first() else { return };
        if others.iter().any(|o| o.len() != first.len() || first.keys().any(|n| !o.contains_key(n))) {
            self.error(p, "every side of an or pattern must bind the same names");
        }
        for (name, binding) in first {
            self.declare(name, binding.clone());
        }
    }

    fn record_pattern(
        &mut self,
        p: &Pattern,
        t: &Ty,
        fields: &[(String, Pattern)],
        rest: Option<&Rest>,
        refutable: bool,
        narrowed: &[String],
    ) {
        let subject = self.subject(t, refutable);
        let Type::Record(r) = &*subject else {
            if !matches!(*subject, Type::Var(_)) {
                self.no_shape(p, t, "a record");
            }
            for (_, sub) in fields {
                self.bind_pattern(sub, &var(), refutable, &[]);
            }
            if let Some(rest) = rest {
                self.bind(&rest.name, &var(), rest.pos.line, rest.pos.col);
            }
            return;
        };
        let mut left = r.fields.clone();
        for (name, sub) in fields {
            let Some(at) = left.iter().position(|f| *f.name == **name) else {
                self.error(p, format!("record has no field '{name}'"));
                self.bind_pattern(sub, &var(), refutable, &[]);
                continue;
            };
            let mut ft = self.resolve(&alone(r, &left.remove(at)));
            if let (true, Type::Opt(inner)) = (narrowed.contains(name), &*ft.clone()) {
                ft = inner.clone();
            }
            self.bind_pattern(sub, &ft, refutable, &[]);
        }
        if let Some(rest) = rest {
            let t = Rc::new(Type::Record(RecordType { fields: left }));
            self.bind(&rest.name, &t, rest.pos.line, rest.pos.col);
        }
    }
}
