//! Constraints that read the fields beside them, as in
//! `{lo: num, hi: num where it > lo}`. One says something about the whole
//! record, so it holds only while its field and the ones it reads stay
//! together.

use crate::algebra::{open, widen};
use crate::checker::{literal_value, Checker};
use crate::effects::Span;
use crate::pred::{eval, Const};
use crate::print;
use crate::types::*;
use monty_syntax::ast::*;
use std::rc::Rc;

/// Every name a constraint mentions. A name whose length is all it asks for
/// comes with true.
fn names<'a>(e: &'a Expr, out: &mut Vec<(&'a str, bool)>) {
    match &e.kind {
        ExprKind::Name(n) => out.push((n, false)),
        ExprKind::Unary(_, x) | ExprKind::Attr(x, _) | ExprKind::Maybe(x) => names(x, out),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => [a, b].into_iter().for_each(|x| names(x, out)),
        ExprKind::List(items) | ExprKind::Tuple(items) => items.iter().for_each(|x| names(x, out)),
        ExprKind::FString(parts) => parts.iter().for_each(|p| {
            if let FPart::Expr(x) = p {
                names(x, out);
            }
        }),
        ExprKind::Near { left, right, within } => {
            [Some(left), Some(right), within.as_ref()].into_iter().flatten().for_each(|x| names(x, out));
        }
        ExprKind::Slice(x, from, to) => {
            [Some(x), from.as_ref(), to.as_ref()].into_iter().flatten().for_each(|x| names(x, out));
        }
        ExprKind::If { cond, then, other } => [cond, then, other].into_iter().for_each(|x| names(x, out)),
        ExprKind::Call(f, args) => {
            let len = matches!(&f.kind, ExprKind::Name(n) if n == "len");
            for a in &args.positional {
                match &a.kind {
                    ExprKind::Name(n) if len => out.push((n, true)),
                    _ => names(a, out),
                }
            }
        }
        _ => {}
    }
}

/// Whether a constraint asks a list for its length and nothing else.
pub(crate) fn only_length(r: &Refinement) -> bool {
    let mut found = Vec::new();
    names(&r.pred, &mut found);
    found.iter().all(|(n, len)| *n != "it" || *len)
}

/// The fields a field's constraint reads, or nothing for one that stands by
/// itself.
fn read_by<'a>(r: &'a RecordType, f: &'a Field) -> Vec<(&'a str, bool)> {
    let mut found = Vec::new();
    if let Type::Refined(rule) = &*f.ty {
        names(&rule.pred, &mut found);
        found.retain(|(n, _)| *n != "it" && r.get(n).is_some());
    }
    found
}

fn leans(r: &RecordType, f: &Field) -> bool {
    !read_by(r, f).is_empty()
}

/// The field whose constraint reads this one, and whether its length is all
/// that is asked for.
pub(crate) fn reader<'a>(r: &'a RecordType, name: &str) -> Option<(&'a Field, bool)> {
    let read = |f: &'a Field| {
        let mut asked = read_by(r, f).into_iter().filter(|(n, _)| *n == name).peekable();
        asked.peek()?;
        Some((f, asked.all(|(_, len)| len)))
    };
    let own = || {
        let f = r.get(name).filter(|f| leans(r, f))?;
        if let Type::Refined(rule) = &*f.ty { Some((f, only_length(rule))) } else { None }
    };
    let found: Vec<_> = r.fields.iter().filter_map(read).chain(own()).collect();
    found.iter().find(|(_, len)| !len).or(found.first()).copied()
}

/// The constrained fields of `a` that `b` holds without the constraint, or
/// holds a field they read. Each comes with the fields that must not change
/// for it to stay true.
pub(crate) fn lost<'a>(a: &'a RecordType, b: &RecordType) -> Vec<(&'a Field, Vec<&'a str>)> {
    let ruled = |f: &Field| b.get(&f.name).is_some_and(|g| matches!(*g.ty, Type::Refined(_)));
    let fields = a.fields.iter().filter(|f| matches!(*f.ty, Type::Refined(_)) && !ruled(f));
    let read = |f: &'a Field| std::iter::once(&*f.name).chain(read_by(a, f).into_iter().map(|(n, _)| n));
    fields.map(|f| (f, read(f).filter(|n| b.get(n).is_some()).collect::<Vec<_>>())).filter(|(_, on)| !on.is_empty()).collect()
}

/// A field's type once it is out of its record, where a constraint on the
/// fields beside it has nothing to read.
pub(crate) fn alone(r: &RecordType, f: &Field) -> Ty {
    match &*f.ty {
        Type::Refined(rule) if leans(r, f) => rule.base.clone(),
        _ => f.ty.clone(),
    }
}

/// A record made of parts, each field with the spread it came from. A
/// constraint survives where it and all it reads came together.
pub(crate) fn joined(parts: Vec<(Name, Ty, Option<usize>)>) -> Ty {
    let field = |(name, ty, _): &(Name, Ty, Option<usize>)| Field { name: name.clone(), ty: ty.clone(), default: None };
    let whole = RecordType { fields: parts.iter().map(field).collect() };
    let from = |n: &str| parts.iter().find(|(name, ..)| **name == *n).and_then(|p| p.2);
    let mut fields = whole.fields.clone();
    for (f, (.., origin)) in fields.iter_mut().zip(&parts) {
        if origin.is_none() || read_by(&whole, f).iter().any(|(n, _)| from(n) != *origin) {
            f.ty = alone(&whole, f);
        }
    }
    Rc::new(Type::Record(RecordType { fields }))
}

/// The record behind a value, or behind the rows of a table.
fn record_in(t: &Ty) -> Option<RecordType> {
    match &*open(&widen(t)) {
        Type::Record(r) => Some(r.clone()),
        Type::Table(row) => record_in(row),
        Type::Opt(x) => record_in(x),
        _ => None,
    }
}

impl Checker {
    /// Whether the fields of a record written out satisfy the constraint on
    /// one of them, which only values in sight can show.
    pub(crate) fn holds_beside(&self, r: &RecordType, f: &Field, value: &dyn Fn(&str) -> Option<Const>) -> bool {
        let Type::Refined(rule) = &*f.ty else { return true };
        let scope = |n: &str| value(if n == "it" { &f.name } else { n });
        !leans(r, f) || eval(&rule.pred, &scope) == Ok(Const::Bool(true))
    }

    /// The part of `node` that a field beside it is judged by. `whole` is for
    /// a change to the field itself, or to how long it is.
    pub(crate) fn beside(&self, node: &Expr, whole: bool) -> Option<(Expr, String, String, Ty)> {
        let (of, name) = match &node.kind {
            ExprKind::Attr(x, name) => (x, name.as_str()),
            ExprKind::Index(x, key) => match &key.kind {
                ExprKind::Str(name) => (x, name.as_str()),
                _ => return self.beside(x, false),
            },
            ExprKind::Maybe(x) => return self.beside(x, false),
            _ => return None,
        };
        let t = self.resolve(&self.type_at(of));
        if let Some(r) = record_in(&t) {
            let reads = |f: &&Field| {
                let items = matches!(&*f.ty, Type::Refined(rule) if !only_length(rule));
                let own = (whole || items) && *f.name == *name && leans(&r, f);
                own || read_by(&r, f).iter().any(|(n, len)| *n == name && (whole || !len))
            };
            if let Some(f) = r.fields.iter().find(reads) {
                let rule = format!("{} is {}", f.name, self.pretty(&f.ty));
                return Some(((**of).clone(), name.into(), rule, t));
            }
        }
        self.beside(of, false)
    }

    /// Refuses a change to one field that would leave another unjudged. `value`
    /// is what an assignment puts there.
    pub(crate) fn apart_from(&mut self, at: Span, node: &Expr, value: Option<&Expr>) -> bool {
        let Some((of, name, rule, t)) = self.beside(node, true) else { return true };
        let (path, shown) = (print::expr(&of), self.pretty(&t));
        let direct = matches!(&node.kind, ExprKind::Attr(x, _) | ExprKind::Index(x, _) if x.id == of.id);
        let hint = match value.filter(|_| direct && matches!(*widen(&t), Type::Record(_))) {
            Some(v) => format!("{path} = {{...{path}, {name}: {}}} as {shown}", print::expr(v)),
            None => format!("build the new value and convert it, as {shown}"),
        };
        self.error_try(at, format!("{path}.{name} cannot change by itself, because {rule}"), hint);
        false
    }

    /// Refuses a second name through which a field could change and leave the
    /// one that reads it unjudged. `want` is the type written for the name.
    pub(crate) fn alias_apart(&mut self, at: Span, name: &str, value: &Expr, want: Option<&Ty>) {
        if !matches!(value.kind, ExprKind::Name(_) | ExprKind::Attr(..) | ExprKind::Index(..)) {
            return;
        }
        let have = self.resolve(&self.type_at(value));
        let path = print::expr(value);
        if let (Type::Record(a), Some(b)) = (&*open(&have), want.and_then(|w| record_in(&self.resolve(w)))) {
            let lost = |f: &&Field| b.get(&f.name).is_none() && read_by(a, f).iter().any(|(n, _)| b.get(n).is_some());
            if let Some(f) = a.fields.iter().find(lost) {
                let (rule, shown) = (self.pretty(&f.ty), self.pretty(&have));
                self.error_try(
                    at,
                    format!("{name} and {path} would be one value, and a change to {name} would skip {}, {rule}", f.name),
                    format!("give {name} the type {shown}, or copy it, {{...{path}}}"),
                );
                return;
            }
        }
        let copy = match &*open(&widen(&have)) {
            Type::Record(_) => format!("{{...{path}}}"),
            Type::List(_) => format!("{path}[:]"),
            _ => return,
        };
        if let Some((.., rule, _)) = self.beside(value, true) {
            self.error_try(
                at,
                format!("{name} and {path} would be one value, and {rule}"),
                format!("copy it, {copy}"),
            );
        }
    }

    /// What a record literal, or a default, gives a field, where it is written
    /// out.
    pub(crate) fn in_sight(node: Option<&Expr>, default: Option<&Lit>) -> Option<Const> {
        node.map_or_else(|| default.map(Const::from), literal_value)
    }

    /// The conversion that judges a record written out field by field.
    pub(crate) fn leaning_hint(&self, node: &Expr, want: &Ty) -> Option<String> {
        let r = record_in(want)?;
        let written = matches!(node.kind, ExprKind::Record(_)) && r.fields.iter().any(|f| leans(&r, f));
        written.then(|| format!("{} as {}", print::expr(node), self.pretty(want)))
    }
}
