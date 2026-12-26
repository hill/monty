//! The type of every expression that is not a call.

use crate::beside::{alone, joined, only_length};
use crate::algebra::{
    any_inner, boolean, contains_param, dist, dur, list, multiply, num, numeric, opaque, open as open_type, opt, orderable, raise, short,
    text, var, widen,
};
use crate::calls::absent;
use crate::checker::{literal_value, span_of, Checker, Head, Scope, JSON_HINT};
use crate::effects::Span;
use crate::pred::Const;
use crate::print;
use crate::services::builtin_need;
use crate::spelling;
use crate::types::*;
use crate::writes::Ran;
use crate::{Callee, OccKind};
use monty_syntax::ast::*;
use std::rc::Rc;

/// The members a handle answers directly. None of them costs a model, which is
/// why they are attributes and every model-backed operation is a method.
fn handle_attr(name: &str, attr: &str) -> Option<Ty> {
    match (name, attr) {
        ("Image" | "Region", "width" | "height" | "x" | "y") => Some(num()),
        ("Colour", "r" | "g" | "b" | "a" | "luma") => Some(num()),
        ("Colour", "hex") => Some(text()),
        ("Region" | "Clip", "label") => Some(text()),
        ("Region" | "Clip", "score") => Some(num()),
        ("Audio" | "Video" | "Clip" | "Transcript", "start") => Some(dur()),
        _ => None,
    }
}

pub(crate) fn is_handle(t: &Ty, names: &[&str]) -> bool {
    matches!(&**t, Type::Opaque(n) if names.contains(&&**n))
}

const PICTURES: &[&str] = &["Image", "Region"];
const MEDIA: &[&str] = &["Image", "Region", "Audio", "Transcript", "Video", "Clip"];

/// The payloads of two operands, and whether either was a distribution, so an
/// operator is typed on the payloads and lifted back afterwards.
fn lift(a: &Ty, b: &Ty) -> (Ty, Ty, bool) {
    let payload = |t: &Ty| if let Type::Dist(x) = &**t { (x.clone(), true) } else { (t.clone(), false) };
    let ((a, x), (b, y)) = (payload(a), payload(b));
    (a, b, x || y)
}

fn lifted(t: Ty, lift: bool) -> Ty {
    if lift { dist(t) } else { t }
}

fn is_num(t: &Ty) -> bool {
    if let Type::Dist(x) = &**t { numeric(x) } else { numeric(t) }
}

fn is_evidence(t: &Ty) -> bool {
    matches!(&**t, Type::Dist(x) if **x == Type::Bool)
}

/// The constraint on a list, the one constrained type whose values can change
/// in place.
pub(crate) fn list_rule(t: &Ty) -> Option<&Refinement> {
    let Type::Refined(r) = &**t else { return None };
    matches!(*widen(t), Type::List(_)).then_some(r)
}

fn is_var(t: &Ty) -> bool {
    matches!(**t, Type::Var(_))
}

/// A column's element, or the plain value that broadcasts beside one.
fn element(t: &Ty) -> Ty {
    if let Type::Col(x) = &**t { x.clone() } else { t.clone() }
}

/// Whether the type of the slot an expression sits in can tell it anything.
/// Everywhere else the expression is typed alone, so a mismatch is reported
/// against the whole slot.
fn open(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Hole | ExprKind::Missing | ExprKind::Record(_) | ExprKind::List(_) => true,
        ExprKind::Fn(f) => f.params.iter().any(|p| p.ty.is_none()),
        ExprKind::Tuple(xs) => xs.is_empty() || xs.iter().any(open),
        ExprKind::Unary(_, x) => open(x),
        ExprKind::Binary(_, a, b) => open(a) || open(b),
        ExprKind::If { then, other, .. } => open(then) || open(other),
        ExprKind::Match(_, arms) => arms.iter().any(|a| match &a.body {
            ArmBody::Expr(e) => open(e),
            ArmBody::Block(b) => open_block(b),
        }),
        ExprKind::Provide(_, body) => open_block(body),
        _ => rows_written_out(e),
    }
}

/// `Table([...])`, whose rows are literals the slot can type.
fn rows_written_out(e: &Expr) -> bool {
    let ExprKind::Call(f, args) = &e.kind else { return false };
    matches!(&f.kind, ExprKind::Name(n) if n == "Table")
        && matches!(&args.positional[..], [Expr { kind: ExprKind::List(_), .. }])
}

fn open_block(body: &[Stmt]) -> bool {
    matches!(body.last(), Some(Stmt { kind: StmtKind::Expr(e), .. }) if open(e))
}

impl Checker {
    pub(crate) fn expr(&mut self, node: &Expr) -> Ty {
        self.expect_type(node, None)
    }

    /// Types an expression for a slot that wants `expected`.
    pub(crate) fn expect_type(&mut self, node: &Expr, expected: Option<&Ty>) -> Ty {
        let slot = expected;
        let mut expected = expected.filter(|_| open(node)).map(|t| self.resolve(t));
        // A literal is present, so an optional slot asks it for what it holds.
        let literal = matches!(node.kind, ExprKind::List(_) | ExprKind::Tuple(_) | ExprKind::Record(_) | ExprKind::Fn(_));
        if let (true, Some(Type::Opt(inner))) = (literal, expected.as_deref()) {
            expected = Some(self.resolve(inner));
        }
        let mut t = self.infer(node, expected.as_ref());
        if let (Some(before), Some(want)) = (self.w.before.get(&node.id).cloned(), slot) {
            let mut fits = |t: &Ty| {
                let mark = self.w.subst.mark();
                let fits = self.w.subst.assignable(t, want);
                self.w.subst.rollback(mark);
                fits
            };
            if !fits(&t) && fits(&before) {
                t = before;
            }
        }
        self.w.out.types.insert(node.id, t.clone());
        if matches!(*t, Type::Dist(_)) {
            self.distribution_source(node);
        }
        self.read_after(node, &t);
        // A literal that leaves out a default, or stands for a map, is the
        // type it is wanted at from here on.
        if let (ExprKind::Record(_), Some(want)) = (&node.kind, expected) {
            let made = matches!(*want, Type::Record(_) | Type::Map(..));
            if made && !self.w.subst.assignable(&t, &want) && self.fits(node, &t, &want) {
                t = self.resolve(&want);
            }
        }
        t
    }

    /// The type of an expression, with every variable known so far filled in.
    fn known(&mut self, node: &Expr) -> Ty {
        let t = self.expr(node);
        self.resolve(&t)
    }

    /// The same, reading a constrained type as its base.
    pub(crate) fn plain(&mut self, node: &Expr) -> Ty {
        widen(&self.known(node))
    }

    fn infer(&mut self, node: &Expr, expected: Option<&Ty>) -> Ty {
        match &node.kind {
            ExprKind::Num(_) => num(),
            ExprKind::Dur(_) => dur(),
            ExprKind::Str(_) => text(),
            ExprKind::Bool(_) => boolean(),
            // `let x = missing` and then `x = 3` infers `num?`.
            ExprKind::Missing => opt(var()),
            ExprKind::Hole => self.hole(node, expected),
            ExprKind::FString(parts) => {
                for part in parts {
                    if let FPart::Expr(e) = part {
                        // The two sides of a ?? only print, so they need not agree.
                        self.w.printed = Some(e.id);
                        self.expr(e);
                    }
                }
                text()
            }
            ExprKind::Fn(f) => self.fn_expr(node, f, expected),
            ExprKind::Name(name) => self.name_expr(node, name),
            ExprKind::List(items) => self.list_expr(items, expected),
            ExprKind::Tuple(items) => {
                let wanted = match expected.map(|t| &**t) {
                    Some(Type::Tuple(parts)) => parts.clone(),
                    _ => vec![],
                };
                let parts = items.iter().enumerate().map(|(i, item)| {
                    let t = self.expect_type(item, wanted.get(i));
                    self.resolve(&t)
                });
                Rc::new(Type::Tuple(parts.collect()))
            }
            ExprKind::Record(items) => {
                self.w.out.built.remove(&node.id);
                self.record_expr(items, expected)
            }
            ExprKind::Unary(op, x) => {
                let t = self.plain(x);
                self.unary(node, *op, &t)
            }
            ExprKind::Near { left, right, within } => self.near(node, left, right, within.as_deref()),
            ExprKind::Binary(op, a, b) => {
                let (lt, rt) = if a.kind == ExprKind::Hole {
                    let rt = self.known(b);
                    let want = operand(*op, &rt, expected);
                    let lt = self.expect_type(a, want.as_ref());
                    (self.resolve(&lt), rt)
                } else {
                    let lt = self.known(a);
                    let want = operand(*op, &lt, expected);
                    // The right side of `and` runs once the left one holds, and
                    // of `or` once it does not.
                    let proved = match op {
                        BinOp::And => self.narrowing(a).0,
                        BinOp::Or => self.narrowing(a).1,
                        _ => Scope::default(),
                    };
                    self.scopes.push(proved);
                    let rt = self.expect_type(b, want.as_ref());
                    let survived = self.scopes.pop().unwrap_or_default();
                    if matches!(op, BinOp::And | BinOp::Or) {
                        self.w.survived.insert(node.id, survived);
                    }
                    (lt, self.resolve(&rt))
                };
                // A name that may be missing takes a default even where a test
                // or an assignment has just filled it.
                let known = *op == BinOp::Coalesce && !matches!(*lt, Type::Opt(_) | Type::Missing | Type::Var(_));
                let filled = known && self.declared(a).is_some_and(|t| matches!(*self.resolve(&t), Type::Opt(_)));
                let lt = if filled { opt(lt) } else { lt };
                let (lt, rt) = (self.lend_unit(*op, a, lt.clone(), &rt), self.lend_unit(*op, b, rt, &lt));
                self.binary(node, *op, &lt, &rt)
            }
            ExprKind::Call(f, args) => {
                let from = self.w.heard.len();
                if let (true, Some(Type::Table(row))) = (rows_written_out(node), expected.map(|t| &**t)) {
                    self.w.rows = Some(list(row.clone()));
                }
                let t = self.call(node, f, args);
                self.ran(node, from);
                t
            }
            ExprKind::Method(obj, name, args) => {
                let from = self.w.heard.len();
                let t = self.method(node, obj, name, args);
                self.ran(node, from);
                self.or_missing(obj, t)
            }
            ExprKind::Match(subject, arms) => self.match_expr(node, subject, arms, expected),
            ExprKind::If { cond, then, other } => self.if_expr(node, cond, then, other, expected),
            ExprKind::As { expr, ty, optional } => self.as_expr(node, expr, ty, *optional),
            ExprKind::Attr(obj, name) => {
                let t = self.attr(node, obj, name);
                self.or_missing(obj, t)
            }
            ExprKind::Maybe(x) => {
                let t = self.known(x);
                match &*t {
                    Type::Opt(inner) => self.resolve(inner),
                    Type::Var(_) => t,
                    _ => {
                        let message = format!("?. wants a value that may be missing, got {}", self.pretty(&t));
                        self.error_try(node, message, "use a plain dot")
                    }
                }
            }
            ExprKind::Index(obj, index) => self.index(node, obj, index),
            ExprKind::Slice(obj, start, stop) => self.slice(node, obj, [start.as_deref(), stop.as_deref()]),
            ExprKind::Pick(obj, x, y) => self.pick(node, obj, [x, y]),
            ExprKind::Provide(layers, body) => self.provide(layers, body, expected),
        }
    }

    /// What a field or a call gives when its receiver is `x?`.
    fn or_missing(&mut self, receiver: &Expr, t: Ty) -> Ty {
        let t = self.resolve(&t);
        let settled = matches!(*t, Type::Opt(_) | Type::Var(_) | Type::Nil);
        if settled || !matches!(receiver.kind, ExprKind::Maybe(_)) { t } else { opt(t) }
    }

    // ── names and literals ─────────────────────────────────────────────

    fn name_expr(&mut self, node: &Expr, name: &str) -> Ty {
        let Some(b) = self.lookup(name).cloned() else {
            if let Some(builtin) = crate::builtins::NAMES.iter().find(|n| **n == name) {
                self.reach_builtin(node, builtin);
                return var();
            }
            let message = format!("unknown name '{name}'");
            if self.pure && self.lookup("it").is_some() {
                return self.error_try(node, message, "where it >= 1, since it names the value");
            }
            if let Some(line) = self.further_down(name, node.pos.line) {
                return self.error_try(node, message, format!("{name} is declared further down, on line {line}"));
            }
            let near = || {
                let known = self.scopes.iter().flat_map(|s| s.keys().map(|k| &**k));
                spelling::slip(name, known.chain(crate::builtins::NAMES.iter().copied())).map(String::from)
            };
            let package = || self.loader.ships(name).then(|| format!("use \"{name}\" at the top of the file"));
            return match package().or_else(|| spelling::name(name)).or_else(near) {
                Some(hint) => self.error_try(node, message, hint),
                None => self.error(node, message),
            };
        };
        if b.line > 0 && self.scopes.iter().any(|s| s.contains_key(name)) {
            self.occurs(node.into(), name, &b.ty, Span { line: b.line, col: b.col, end: b.end }, OccKind::Value);
        }
        if self.w.quiet != Some(node.id) {
            self.mention(name, &b.needs, b.def, node.into());
            self.may_run(&b);
        }
        let t = self.resolve(&b.ty);
        self.instantiate(&t)
    }

    /// Charges a mention of a builtin with the host service behind it.
    pub(crate) fn reach_builtin(&mut self, node: &Expr, name: &str) {
        if let Some(service) = builtin_need(name) {
            self.reach(service, node.into());
        }
    }

    fn fn_expr(&mut self, node: &Expr, f: &FnExpr, expected: Option<&Ty>) -> Ty {
        let def = self.w.effects.enter("", node.pos.line, node.pos.col);
        // Making a function charges whoever makes it, since from there it can
        // go anywhere. One bound to a name is charged where the name is used.
        if self.w.quiet != Some(node.id) {
            let frame = self.w.frames.last().expect("the top level is always there");
            self.w.effects.reach_def(frame.def, def, &frame.provided, node.into());
            self.w.heard.push(Ran::Def(def));
        }
        let expected = expected.and_then(|t| if let Type::Fn(f) = &**t { Some(f.clone()) } else { None });
        let head = Head {
            at: node.into(),
            name: None,
            what: "an anonymous fn".into(),
            tyvars: None,
            params: &f.params,
            ret: f.ret.as_ref(),
            expected,
            def,
        };
        self.fn_body(head, &f.body, true)
    }

    fn list_expr(&mut self, items: &[Expr], expected: Option<&Ty>) -> Ty {
        let wanted = match expected.map(|t| &**t) {
            Some(Type::List(x)) => x.clone(),
            _ => var(),
        };
        let gaps = items.iter().any(|i| i.kind == ExprKind::Missing);
        let types: Vec<Ty> = items
            .iter()
            .map(|item| {
                let t = self.expect_type(item, Some(&wanted));
                self.given_away(item).unwrap_or(t)
            })
            .collect();
        let types = if matches!(*self.resolve(&wanted), Type::Var(_)) { self.with_gaps(items, types) } else { types };
        // Items short of what is wanted may still be literals that fit it,
        // which whoever wants the list judges one by one.
        let fits = types.iter().all(|t| self.w.subst.assignable(t, &wanted));
        if let (false, Some(t)) = (fits, self.judged_apart(items, &types, &wanted)) {
            return list(t);
        }
        let elem = if fits { wanted } else if gaps { opt(var()) } else { var() };
        for (item, t) in items.iter().zip(types) {
            if !self.w.subst.assignable(&t, &elem) {
                let (have, want) = (self.pretty(&t), self.pretty(&elem));
                self.error(item, format!("list elements must share a type, got {have} in a list[{want}]"));
            }
        }
        list(elem)
    }

    /// Rows written side by side, where one has `missing` in a field another
    /// has a value for. That field may be missing in every row. Only a row
    /// written here will do, because one with a name of its own could be given
    /// a gap through the list.
    fn with_gaps(&self, items: &[Expr], types: Vec<Ty>) -> Vec<Ty> {
        let mut rows = Vec::new();
        for (item, t) in items.iter().zip(&types) {
            match (&item.kind, &*self.resolve(t)) {
                (ExprKind::Record(_), Type::Record(r)) => rows.push(r.clone()),
                _ => return types,
            }
        }
        if rows.is_empty() {
            return types;
        }
        let absent = |t: &Ty| match &**t {
            Type::Missing => true,
            Type::Opt(x) => matches!(**x, Type::Var(_)),
            _ => false,
        };
        let some = |name: &str, gap: bool| rows.iter().any(|r| r.get(name).is_some_and(|f| absent(&self.resolve(&f.ty)) == gap));
        let split: Vec<Name> =
            rows[..1].iter().flat_map(|r| &r.fields).map(|f| f.name.clone()).filter(|n| some(n, true) && some(n, false)).collect();
        for f in rows.iter_mut().flat_map(|r| &mut r.fields).filter(|f| split.contains(&f.name)) {
            f.ty = match &*self.resolve(&f.ty) {
                Type::Missing => opt(var()),
                Type::Opt(_) => f.ty.clone(),
                _ => opt(f.ty.clone()),
            };
        }
        rows.into_iter().map(|r| Rc::new(Type::Record(r))).collect()
    }

    /// The type of a list whose items fit what is wanted only as literals. A
    /// 0 takes any unit and a 2 beside it does not, so rows holding the two
    /// share no type until the slot judges them.
    fn judged_apart(&mut self, items: &[Expr], types: &[Ty], wanted: &Ty) -> Option<Ty> {
        if matches!(**wanted, Type::Var(_)) {
            return None;
        }
        let beside = std::mem::replace(&mut self.w.beside, true);
        let all = items.iter().zip(types).all(|(item, t)| self.fits(item, t, wanted));
        self.w.beside = beside;
        let odd = types.iter().find(|t| !self.w.subst.assignable(t, wanted));
        odd.filter(|_| all).cloned()
    }

    fn record_expr(&mut self, items: &[RecordItem], expected: Option<&Ty>) -> Ty {
        let wanted = match expected.map(|t| &**t) {
            Some(Type::Record(r)) => Some(r.clone()),
            _ => None,
        };
        let held = match expected.map(|t| &**t) {
            Some(Type::Map(_, v)) => Some(v.clone()),
            _ => None,
        };
        let mut out: Vec<(Name, Ty, Option<usize>)> = Vec::new();
        let mut put = |name: Name, t: Ty, from: Option<usize>| match out.iter_mut().find(|(n, ..)| *n == name) {
            Some(slot) => (slot.1, slot.2) = (t, from),
            None => out.push((name, t, from)),
        };
        for (at, item) in items.iter().enumerate() {
            match item {
                RecordItem::Field(name, v) => {
                    let want = wanted.as_ref().and_then(|r| r.get(name)).map(|f| f.ty.clone()).or_else(|| held.clone());
                    let t = self.expect_type(v, want.as_ref());
                    let t = self.given_away(v).unwrap_or_else(|| self.resolve(&t));
                    // Nothing else holds a record being written, so a field
                    // can take the wider type it is wanted at.
                    let wider = want.filter(|w| self.w.subst.assignable(&t, w));
                    put(name.as_str().into(), wider.map_or(t, |w| self.resolve(&w)), None);
                }
                RecordItem::Spread(v) => {
                    let t = self.known(v);
                    match &*widen(&t) {
                        Type::Record(r) => {
                            r.fields.iter().for_each(|f| put(f.name.clone(), f.ty.clone(), Some(at)));
                        }
                        Type::Var(_) => {}
                        _ => {
                            let shown = self.pretty(&t);
                            let message = format!("can only spread a record, got {shown}");
                            self.error_try(v, message, "{...receipt, seen: 3s}");
                        }
                    }
                }
            }
        }
        joined(out)
    }

    // ── values under a constraint ──────────────────────────────────────

    /// The constraint a value is reached through, and the part of the
    /// expression that has it.
    /// A change that keeps every length passes a constraint on nothing else.
    fn constrained(&self, node: &Expr, grows: bool) -> Option<(String, Ty)> {
        let t = self.resolve(&self.type_at(node));
        if list_rule(&t).is_some_and(|r| grows || !only_length(r)) {
            return Some((print::expr(node), t));
        }
        match &node.kind {
            ExprKind::Attr(x, _) | ExprKind::Index(x, _) | ExprKind::Maybe(x) => self.constrained(x, false),
            _ => None,
        }
    }

    /// Refuses a change in place to something a constraint has judged, since
    /// only a conversion judges it again.
    pub(crate) fn unchanged(&mut self, at: Span, what: &str, reached: &Expr, grows: bool) -> bool {
        let Some((path, t)) = self.constrained(reached, grows) else { return true };
        let shown = self.pretty(&t);
        self.error_try(
            at,
            format!("{what} would change {path} in place, and nothing would check {shown} again"),
            format!("build the new value and convert it, as {shown}"),
        );
        false
    }

    /// Refuses a second name whose type has forgotten the constraint on the
    /// value, because a change through it would not be judged.
    pub(crate) fn remembers(&mut self, at: Span, name: &str, value: &Expr, want: &Ty) {
        self.alias_apart(at, name, value, Some(want));
        if !matches!(value.kind, ExprKind::Name(_) | ExprKind::Attr(..) | ExprKind::Index(..)) {
            return;
        }
        let have = self.resolve(&self.type_at(value));
        if list_rule(&have).is_some() && !matches!(*self.resolve(want), Type::Refined(_)) {
            let (path, shown) = (print::expr(value), self.pretty(&have));
            self.error_try(
                at,
                format!("{name} and {path} would be one value, and a change to {name} would skip {shown}"),
                format!("give {name} the type {shown}"),
            );
        }
    }

    fn if_expr(&mut self, node: &Expr, cond: &Expr, then: &Expr, other: &Expr, expected: Option<&Ty>) -> Ty {
        self.condition(cond);
        let (yes, no) = self.narrowing(cond);
        let mut branch = |scope: Scope, e: &Expr| {
            let t = self.in_scope(scope, |c| c.expect_type(e, expected));
            self.resolve(&t)
        };
        let (a, b) = (branch(yes, then), branch(no, other));
        if self.w.subst.assignable(&b, &a) {
            return self.resolve(&a);
        }
        if self.w.subst.assignable(&a, &b) {
            return self.resolve(&b);
        }
        let (a, b) = (self.pretty(&a), self.pretty(&b));
        self.error(node, format!("the branches of if disagree: {a} and {b}"))
    }

    fn as_expr(&mut self, node: &Expr, inner: &Expr, ty: &TypeExpr, optional: bool) -> Ty {
        let held = self.known(inner);
        let t = self.annotation(ty, node.into());
        self.w.out.targets.insert(node.id, t.clone());
        if is_var(&t) {
            return t;
        }
        if contains_param(&t) {
            return self.error(node, "cannot convert to a type parameter; conversion needs a concrete type");
        }
        if let Some((have, want)) = self.unit_clash(&held, &t, &mut vec![]) {
            let message = format!("as does not convert {} to {}", self.pretty(&have), self.pretty(&want));
            let hint = self.rate_hint(&have, &want);
            return self.error_try(node, message, hint);
        }
        if optional && !matches!(*t, Type::Opt(_)) { opt(t) } else { t }
    }

    // ── reaching into a value ──────────────────────────────────────────

    /// A field hovers with its own type.
    pub(crate) fn field_occurs(&mut self, node: &Expr, name: &str, t: &Ty) {
        let at = span_of(node.pos.line, node.pos.col, name);
        self.occurs(at, name, t, at, OccKind::Value);
    }

    fn attr(&mut self, node: &Expr, obj: &Expr, name: &str) -> Ty {
        let ot = self.plain(obj);
        match &*ot {
            Type::Json => self.error_try(node, "Json has no fields until it is converted", JSON_HINT),
            Type::Var(_) => var(),
            Type::Record(r) => {
                let Some(f) = r.get(name) else { return self.error(node, format!("record has no field '{name}'")) };
                self.field_occurs(node, name, &f.ty);
                let t = self.resolve(&alone(r, f));
                self.instantiate(&t)
            }
            // What is known of a record is known of each of its fields.
            Type::Dist(x) if matches!(&*self.resolve(x), Type::Record(r) if r.get(name).is_some()) => {
                let Type::Record(r) = &*self.resolve(x) else { return var() };
                let Some(f) = r.get(name) else { return var() };
                let t = dist(widen(&self.resolve(&f.ty)));
                self.field_occurs(node, name, &t);
                t
            }
            Type::Module(m) => {
                let Some(t) = self.module_value(node, m, name) else {
                    let shown = self.pretty(&ot);
                    let message = format!("{shown} has no '{name}'");
                    return match self.meant(&ot, name) {
                        Some(close) => self.error_try(node, message, close),
                        None => self.error(node, message),
                    };
                };
                self.instantiate_value(&t)
            }
            Type::Service(s) => {
                let Some((_, t)) = s.ops.iter().find(|(n, _)| **n == *name) else {
                    return match self.derived_from(obj, s, name).as_deref() {
                        Some(Type::Module(m)) => {
                            let t = self.module_value(node, m, name).unwrap_or_else(var);
                            self.instantiate(&t)
                        }
                        _ => self.no_op(node, s, name),
                    };
                };
                self.reach(&s.name, node.into());
                self.field_occurs(node, name, t);
                self.instantiate(t)
            }
            Type::Table(row) => {
                let Some(t) = self.column_field(node, &ot, row, name) else { return var() };
                // A constraint judges values going in. What comes out is a num
                // that arithmetic and `sum` can take.
                let base = if let Type::Refined(r) = &*t { r.base.clone() } else { t };
                let column = Rc::new(Type::Col(base));
                self.field_occurs(node, name, &column);
                column
            }
            Type::Opaque(n) => {
                if let Some(t) = handle_attr(n, name) {
                    self.field_occurs(node, name, &t);
                    return t;
                }
                if &**n == "Region" && matches!(name, "box" | "conf" | "evidence") {
                    return self.error_try(
                        node,
                        format!("Region has no field '{name}'"),
                        "r.x, r.y, r.width, r.height, r.label, r.score, or r @ 0.8",
                    );
                }
                self.no_field(node, &ot, name)
            }
            _ => self.no_field(node, &ot, name),
        }
    }

    fn no_field(&mut self, node: &Expr, ot: &Ty, name: &str) -> Ty {
        let shown = self.pretty(ot);
        let message = format!("{shown} has no field '{name}'");
        if let Type::Opt(inner) = &**ot {
            if matches!(&*crate::algebra::open(&self.resolve(inner)), Type::Record(r) if r.get(name).is_some()) {
                let of = if let ExprKind::Attr(obj, _) = &node.kind { print::expr(obj) } else { "x".into() };
                return self.error_try(node, message, absent(&of, name, ""));
            }
        }
        self.error(node, message)
    }

    pub(crate) fn no_op(&mut self, node: &Expr, s: &ServiceType, name: &str) -> Ty {
        let have: Vec<_> = s.ops.iter().map(|(n, _)| n.to_string()).collect();
        let service = short(&s.name);
        self.error_try(node, format!("{service} has no operation '{name}'"), format!("it has {}", have.join(", ")))
    }

    /// One of a module's values, charged with whatever it reaches.
    /// What a package calls the thing a wrong name was after.
    pub(crate) fn meant(&self, module: &Ty, name: &str) -> Option<String> {
        let Type::Module(m) = &**module else { return None };
        let known = m.values.iter().map(|(n, _)| &**n).filter(|n| !n.starts_with('_'));
        spelling::member(name, known).map(|close| format!("{}.{close}", self.pretty(module)))
    }

    pub(crate) fn module_value(&mut self, node: &Expr, m: &ModuleType, name: &str) -> Option<Ty> {
        if let Some(d) = self.derived.iter().find(|d| d.id == m.name) {
            let b = d.get(name)?.clone();
            let shown = format!("{}.{name}", short(&m.name));
            self.field_occurs(node, name, &b.ty);
            self.mention(&shown, &b.needs, b.def, node.into());
            self.may_run(&b);
            return Some(b.ty);
        }
        let t = m.values.iter().find(|(n, _)| **n == *name)?.1.clone();
        self.field_occurs(node, name, &t);
        if let Type::Fn(f) = &*t {
            let alias = self.modules.iter().find(|(_, x)| x.key == m.name).map(|(a, _)| a.clone());
            let shown = alias.map_or_else(|| name.to_string(), |a| format!("{a}.{name}"));
            self.mention(&shown, &f.needs, None, node.into());
            let of = self.modules.iter().find(|(_, x)| x.key == m.name);
            let of = of.and_then(|(_, x)| x.values.iter().find(|(n, _)| **n == *name)).map(|(_, b)| b.clone());
            of.iter().for_each(|b| self.may_run(b));
        }
        Some(t)
    }

    /// The type of one field of a table's rows, or None once the mistake is
    /// reported.
    fn column_field(&mut self, node: &Expr, table: &Ty, row: &Ty, name: &str) -> Option<Ty> {
        let row = self.resolve(row);
        if is_var(&row) {
            return Some(var());
        }
        let fields = if let Type::Record(r) = &*row { Some(r) } else { None };
        if let Some(f) = fields.and_then(|r| r.get(name)) {
            return Some(f.ty.clone());
        }
        let hint = if self.core_method(table, name).is_some() {
            format!("{name} is a method, so write t.{name}(...)")
        } else {
            let have = fields.map(|r| r.fields.iter().map(|f| f.name.to_string()).collect::<Vec<_>>().join(", "));
            format!("columns: {}", have.as_deref().unwrap_or("none known"))
        };
        self.error_try(node, format!("table has no column '{name}'"), hint);
        None
    }

    /// Checks a subexpression against one type.
    pub(crate) fn wants(&mut self, node: &Expr, want: &Ty, what: &str) {
        let have = self.expect_type(node, Some(want));
        self.expect(node, &have, want, what);
    }

    fn index(&mut self, node: &Expr, obj: &Expr, index: &Expr) -> Ty {
        let ot = self.plain(obj);
        match &*ot {
            Type::Json => self.error_try(node, "Json cannot be indexed until it is converted", JSON_HINT),
            Type::List(x) => {
                self.wants(index, &num(), "list index");
                x.clone()
            }
            Type::Dist(x) if matches!(*self.resolve(x), Type::List(_)) => {
                self.wants(index, &num(), "list index");
                let Type::List(x) = &*self.resolve(x) else { return var() };
                dist(x.clone())
            }
            Type::Table(x) | Type::Col(x) => {
                let it = self.known(index);
                if matches!(&*it, Type::Col(b) if matches!(**b, Type::Bool | Type::Num | Type::Var(_))) {
                    return self.picked(node, &ot, obj, index);
                }
                let what = if matches!(*ot, Type::Table(_)) { "table index" } else { "column index" };
                if let (ExprKind::Str(field), Type::Table(_)) = (&index.kind, &*ot) {
                    let of = if let ExprKind::Name(n) = &obj.kind { n } else { "t" };
                    return self.error_try(node, "a table's column is a field of it", format!("{of}.{field}"));
                }
                self.expect(index, &it, &num(), what);
                x.clone()
            }
            Type::Map(k, v) => {
                self.map_key(node, k, index);
                v.clone()
            }
            Type::Str => {
                self.wants(index, &num(), "string index");
                text()
            }
            Type::Tuple(parts) => {
                // Each position has its own type, so the position has to be on
                // the page. A computed one has no answer to give.
                let spot = match index.kind {
                    ExprKind::Num(n) if n.fract() == 0.0 => n,
                    _ => return self.error(index, "a tuple position must be a whole number written out"),
                };
                let part = if spot >= 0.0 { parts.get(spot as usize) } else { None };
                part.cloned().unwrap_or_else(|| {
                    let shown = self.pretty(&ot);
                    self.error(index, format!("{shown} has no position {}", crate::print::number(spot)))
                })
            }
            Type::Record(r) => {
                let ExprKind::Str(key) = &index.kind else {
                    return self.error(index, "record keys must be string literals");
                };
                self.w.out.types.insert(index.id, text());
                match r.get(key) {
                    Some(f) => f.ty.clone(),
                    None => self.error(node, format!("record has no field '{key}'")),
                }
            }
            Type::Opaque(n) if PICTURES.contains(&&**n) => {
                self.wants(index, &opaque("Region"), "image index");
                opaque("Image")
            }
            Type::Var(_) => {
                self.expr(index);
                var()
            }
            _ => {
                let shown = self.pretty(&ot);
                self.error(node, format!("cannot index {shown}"))
            }
        }
    }

    fn map_key(&mut self, node: &Expr, key: &Ty, index: &Expr) {
        self.wants(index, key, "map key");
        self.keyable(node.into(), key, "map key");
    }

    fn slice(&mut self, node: &Expr, obj: &Expr, bounds: [Option<&Expr>; 2]) -> Ty {
        let ot = self.plain(obj);
        match &*ot {
            Type::List(_) | Type::Table(_) | Type::Col(_) | Type::Str | Type::Var(_) => {
                for b in bounds.into_iter().flatten() {
                    self.wants(b, &num(), "slice bound");
                }
                ot
            }
            Type::Opaque(n) if matches!(&**n, "Audio" | "Video" | "Clip") => {
                for b in bounds.into_iter().flatten() {
                    let t = self.known(b);
                    if !matches!(*t, Type::Num | Type::Dur | Type::Var(_)) {
                        let shown = self.pretty(&t);
                        self.error(b, format!("slice bound wants num or dur, got {shown}"));
                    }
                }
                if &**n == "Audio" { ot } else { opaque("Video") }
            }
            _ => {
                // A native type whose package can slice it takes the notation.
                let method = self.package_method(node, &ot, "slice");
                if let (Type::Opaque(_), Some(_)) = (&*ot, method) {
                    for b in bounds.into_iter().flatten() {
                        self.wants(b, &num(), "slice bound");
                    }
                    return ot;
                }
                let shown = self.pretty(&ot);
                self.error(node, format!("cannot slice {shown}"))
            }
        }
    }

    /// Each axis is an index or a slice, and an index drops that axis, so two
    /// indexes give a Colour, one gives a row or a column, and none a view.
    fn pick(&mut self, node: &Expr, obj: &Expr, axes: [&Axis; 2]) -> Ty {
        let ot = self.plain(obj);
        let mut spans = 0;
        for axis in axes {
            match axis {
                Axis::At(e) => self.wants(e, &num(), "a pixel coordinate"),
                Axis::Span(a, b) => {
                    spans += 1;
                    for e in [a, b].into_iter().flatten() {
                        self.wants(e, &num(), "a pixel bound");
                    }
                }
            }
        }
        if is_var(&ot) {
            return var();
        }
        if !is_handle(&ot, PICTURES) {
            let shown = self.pretty(&ot);
            return self.error_try(
                node,
                format!("cannot read pixels out of {shown}"),
                "two keys read an image, like img[x, y]",
            );
        }
        match spans {
            0 => opaque("Colour"),
            1 => list(opaque("Colour")),
            _ => opaque("Image"),
        }
    }

    // ── assignment ─────────────────────────────────────────────────────

    pub(crate) fn assign(&mut self, target: &Expr, value: &Expr, vt: &Ty) {
        match &target.kind {
            ExprKind::Name(name) => {
                let Some(b) = self.lookup(name).cloned() else {
                    self.error_try(target, format!("unknown name '{name}'"), format!("let {name} = ..."));
                    return;
                };
                let slot = self.assignable_slot(target, value, vt, &b.ty);
                self.expect_at(target.into(), value, vt, &slot, name);
                self.remembers(target.into(), name, value, &slot);
                self.w.out.types.insert(target.id, slot.clone());
                let site = Span { line: b.line, col: b.col, end: b.end };
                self.occurs(target.into(), name, &slot, site, OccKind::Value);
                if matches!(*b.ty, Type::Dist(_)) {
                    self.w.evidence.assigned.insert((b.line, b.col));
                }
                self.assigned(name, vt);
                self.wrote_name(name, vt);
                // Whatever the name now holds may reach what the new value does.
                if let Type::Fn(f) = &*self.resolve(vt) {
                    self.mention(name, &f.needs, None, target.into());
                }
            }
            ExprKind::Index(obj, index) => self.assign_index(target, obj, index, value, vt),
            ExprKind::Attr(obj, _) if matches!(obj.kind, ExprKind::Maybe(_)) => {
                self.error_try(target, "cannot assign through ?.", "test for missing first");
            }
            ExprKind::Attr(obj, name) => self.assign_attr(target, obj, name, value, vt),
            _ => {
                self.error(target, "cannot assign to this");
            }
        }
    }

    fn assign_index(&mut self, target: &Expr, obj: &Expr, index: &Expr, value: &Expr, vt: &Ty) {
        let ot = self.plain(obj);
        let at = Span::from(target);
        if !self.unchanged(at, "this", obj, false) || !self.apart_from(at, target, Some(value)) {
            return;
        }
        match &*ot {
            Type::List(x) => {
                self.wants(index, &num(), "list index");
                self.expect_at(at, value, vt, x, "list element");
            }
            Type::Map(k, v) => {
                self.map_key(target, k, index);
                self.expect_at(at, value, vt, v, "map value");
            }
            Type::Table(row) => {
                self.wants(index, &num(), "table index");
                self.expect_at(at, value, vt, row, "table row");
            }
            // A column held by any other name shares nothing with its table, so
            // there the write is refused rather than lost.
            Type::Col(x) => {
                self.wants(index, &num(), "table index");
                let row = match &obj.kind {
                    ExprKind::Attr(table, name) => match &*widen(&self.resolve(&self.type_at(table))) {
                        Type::Table(row) => Some((self.resolve(row), name)),
                        _ => None,
                    },
                    _ => None,
                };
                let Some((row, name)) = row else {
                    let hint = "t.x[i] = v writes into the table";
                    self.error_try(target, "a column cannot be written to", hint);
                    return;
                };
                // The field, whose constraint reading the column drops.
                let slot = if let Type::Record(r) = &*row { r.get(name).map(|f| f.ty.clone()) } else { None };
                self.expect_at(at, value, vt, slot.as_ref().unwrap_or(x), "table value");
            }
            Type::Record(r) => {
                let ExprKind::Str(key) = &index.kind else {
                    self.error(index, "record keys must be string literals");
                    return;
                };
                self.w.out.types.insert(index.id, text());
                match r.get(key) {
                    Some(f) => {
                        self.expect_at(at, value, vt, &f.ty, key);
                        self.wrote_field(target, key, vt);
                    }
                    None => {
                        self.error(target, format!("record has no field '{key}'"));
                    }
                }
            }
            Type::Var(_) => {
                self.expr(index);
            }
            _ => {
                let shown = self.pretty(&ot);
                self.error(target, format!("cannot assign into {shown}"));
            }
        }
    }

    fn assign_attr(&mut self, target: &Expr, obj: &Expr, name: &str, value: &Expr, vt: &Ty) {
        let ot = self.plain(obj);
        let at = Span::from(target);
        if !self.unchanged(at, "this", obj, false) || !self.apart_from(at, target, Some(value)) {
            return;
        }
        match &*ot {
            Type::Module(_) => {
                let shown = self.pretty(&ot);
                self.error(target, format!("cannot assign into the module '{shown}'"));
            }
            Type::Json => {
                self.error_try(target, "Json has no fields until it is converted", JSON_HINT);
            }
            Type::Table(row) => {
                let Some(ft) = self.column_field(target, &ot, row, name) else { return };
                let held = self.resolve(vt);
                let shown = self.pretty(&held);
                match &*held {
                    Type::Col(x) | Type::List(x) => {
                        // A value read out of a constrained column is plain, so
                        // the constraint is judged as the column is written.
                        let slot = widen(&ft);
                        if !self.w.subst.assignable(x, &slot) {
                            let want = self.pretty(&Rc::new(Type::Col(ft)));
                            self.error(target, format!("{name} wants {want}, got {shown}"));
                        }
                    }
                    Type::Var(_) => {}
                    _ => {
                        self.error_try(
                            target,
                            format!("{name} wants a column or a list, got {shown}"),
                            format!("t[i].{name} = v for one row"),
                        );
                    }
                }
            }
            Type::Record(r) => {
                if let ExprKind::Name(row) = &obj.kind {
                    if self.lookup(row).is_some_and(|b| b.row_copy) {
                        self.error_try(
                            target,
                            format!("{row} is a copy of a table row, so this write would be lost"),
                            format!("t[i].{name} = ..., or a whole column at once, t.{name} = t.{name} * 2"),
                        );
                        return;
                    }
                }
                match r.get(name) {
                    Some(f) => {
                        let slot = self.assignable_slot(target, value, vt, &f.ty);
                        self.expect_at(at, value, vt, &slot, name);
                        self.remembers(at, name, value, &slot);
                        self.wrote_field(target, name, vt);
                    }
                    None => {
                        self.error(target, format!("record has no field '{name}'"));
                    }
                }
            }
            Type::Var(_) => {}
            _ => {
                let shown = self.pretty(&ot);
                self.error(target, format!("cannot assign into {shown}"));
            }
        }
    }

    // ── operators ──────────────────────────────────────────────────────

    fn unary(&mut self, node: &Expr, op: UnOp, t: &Ty) -> Ty {
        let shown = self.pretty(t);
        match (op, &**t) {
            (UnOp::Neg | UnOp::BitNot, Type::Var(_)) => num(),
            (UnOp::Not, Type::Var(_)) => boolean(),
            (UnOp::Neg, _) if is_num(t) => t.clone(),
            (UnOp::Neg, Type::Col(x)) if *widen(x) == Type::Dur || numeric(&widen(x)) => t.clone(),
            (UnOp::Neg, _) => self.error(node, format!("cannot negate {shown}")),
            (UnOp::BitNot, Type::Num) => num(),
            (UnOp::BitNot, _) => self.error(node, format!("~ flips the bits of a number, got {shown}")),
            (UnOp::Not, Type::Bool) => boolean(),
            (UnOp::Not, Type::Dist(x) | Type::Col(x)) if **x == Type::Bool => t.clone(),
            (UnOp::Not, _) => self.error(node, format!("'not' wants a bool, got {shown}")),
        }
    }

    /// A model looks at a video's frames, and a process of its own takes them
    /// out.
    fn films(&mut self, node: &Expr, t: &Ty) {
        if is_handle(t, &["Video", "Clip"]) {
            self.reach("Proc", node.into());
        }
    }

    fn binary(&mut self, node: &Expr, op: BinOp, lt: &Ty, rt: &Ty) -> Ty {
        use BinOp::*;
        if is_var(lt) || is_var(rt) {
            // A comparison gives a bool whatever it compares, but an unknown
            // side may be a distribution or a column of answers.
            return var();
        }
        if op == Coalesce {
            return self.coalesce(node, lt, rt);
        }
        if let (BitXor, ExprKind::Binary(_, a, b)) = (op, &node.kind) {
            // Read as a power by most of those who write it, and the answer
            // would be a wrong number and no complaint.
            if matches!(a.kind, ExprKind::Num(_)) || matches!(b.kind, ExprKind::Num(_)) {
                let hint = format!("{} ** {} for a power, or name both numbers for exclusive or", print::expr(a), print::expr(b));
                return self.error_try(node, "^ is exclusive or, and a power is **", hint);
            }
        }
        let (lt, rt) = (&widen(lt), &widen(rt));
        if matches!(**lt, Type::Col(_)) || matches!(**rt, Type::Col(_)) {
            return self.column_binary(node, op, lt, rt);
        }
        match op {
            At => self.collapse(node, lt, rt),
            Bar if **lt != Type::Num => self.given(node, lt, rt),
            Bar | BitAnd | BitXor | Shl | Shr => {
                if **lt == Type::Num && **rt == Type::Num {
                    return num();
                }
                let message = format!("cannot {} {} and {}", op.source(), self.pretty(lt), self.pretty(rt));
                // `|` sits below the comparisons, so that `d | d > 3` reads as
                // conditioning. The grouping is all that is wrong here.
                if op == Bar && **rt == Type::Bool {
                    return self.error_try(node, message, "bracket it, (a | b) == c");
                }
                self.error(node, message)
            }
            Like => {
                let media = |t: &Ty| is_handle(t, MEDIA);
                let is_text = |t: &Ty| **t == Type::Str;
                if (is_text(lt) || media(lt)) && (is_text(rt) || media(rt)) && (is_text(lt) || is_text(rt)) {
                    self.reach("Model", node.into());
                    self.films(node, lt);
                    self.films(node, rt);
                    return num();
                }
                let (a, b) = (self.pretty(lt), self.pretty(rt));
                self.error(node, format!("cannot take ~ of {a} and {b}"))
            }
            In => self.contains(node, lt, rt),
            And | Or => {
                let logical = |t: &Ty| **t == Type::Bool || is_evidence(t);
                if (is_evidence(lt) || is_evidence(rt)) && logical(lt) && logical(rt) {
                    return dist(boolean());
                }
                self.check_condition(node.into(), lt);
                self.check_condition(node.into(), rt);
                boolean()
            }
            To => {
                if **lt == Type::Num && **rt == Type::Num {
                    return dist(num());
                }
                let (a, b) = (self.pretty(lt), self.pretty(rt));
                self.error_try(node, format!("'to' wants two numbers, got {a} and {b}"), "10 to 100")
            }
            Add | Sub | Mul | Div | Rem | Pow => self.arith(node, op, lt, rt),
            Eq | Ne => self.equality(node, lt, rt),
            Lt | Le | Gt | Ge => self.ordering(node, op, lt, rt),
            Coalesce => unreachable!("handled before widening"),
        }
    }

    /// The operator typed on one value from each side, and the answer a column
    /// of those.
    fn column_binary(&mut self, node: &Expr, op: BinOp, lt: &Ty, rt: &Ty) -> Ty {
        use BinOp::*;
        let left_column = matches!(**lt, Type::Col(_));
        let sign = op.source();
        if op == In && !left_column {
            self.expect(&detached(node), lt, &element(rt), "'in'");
            return boolean();
        }
        if !matches!(op, Add | Sub | Mul | Div | Rem | Pow | Eq | Ne | Lt | Le | Gt | Ge | And | Or) {
            return self.error(node, format!("{sign} does not work on a column"));
        }
        if matches!(**lt, Type::List(_)) || matches!(**rt, Type::List(_)) {
            let (a, b) = (self.pretty(lt), self.pretty(rt));
            return self.error_try(
                node,
                format!("cannot {sign} {a} and {b}"),
                "Column(xs) makes a list a column, t.x.list() makes a column a list",
            );
        }
        if matches!(op, And | Or) && !left_column {
            // A lone bool can settle the answer before the right side runs, and
            // the answer would then be one bool.
            let message = format!("{sign} wants its column on the left, got {}", self.pretty(lt));
            return self.error_try(node, message, format!("t.ok {sign} flag"));
        }
        let t = self.binary(node, op, &element(lt), &element(rt));
        Rc::new(Type::Col(self.resolve(&t)))
    }

    fn near(&mut self, node: &Expr, left: &Expr, right: &Expr, within: Option<&Expr>) -> Ty {
        let (lt, rt) = (self.plain(left), self.plain(right));
        if is_var(&lt) || is_var(&rt) {
            within.into_iter().for_each(|w| {
                self.expr(w);
            });
            return var();
        }
        if matches!(*lt, Type::Col(_)) || matches!(*rt, Type::Col(_)) {
            let mut sides = vec![widen(&element(&lt)), widen(&element(&rt))];
            if let Some(w) = within.filter(|w| !self.bare_tolerance(w, &sides)) {
                sides.push(self.plain(w));
            }
            if sides.iter().all(|s| *s == sides[0]) && (numeric(&sides[0]) || *sides[0] == Type::Dur) {
                return Rc::new(Type::Col(boolean()));
            }
            let (a, b) = (self.pretty(&lt), self.pretty(&rt));
            return self.error(node, format!("near cannot compare {a} and {b}"));
        }
        let (lp, rp, lift) = lift(&lt, &rt);
        if *lp == Type::Str && *rp == Type::Str {
            return self.error_try(
                node,
                "meaning has no default tolerance, state one against the similarity",
                "\"cat\" ~ \"kitten\" > 0.8",
            );
        }
        if is_handle(&lp, &["Region"]) && is_handle(&rp, &["Region"]) {
            let message = "near on regions is designed but not built, docs/proposals/spatial.md has the plan";
            return self.error(node, message);
        }
        // Pixels have no default tolerance. A float's error is a mathematical
        // fact, while anti-aliasing and a GPU's rounding have no size the
        // language can know.
        let pixels = |kind: &str| is_handle(&lp, &[kind]) || is_handle(&rp, &[kind]);
        let (kind, what, hint) = if pixels("Colour") {
            ("Colour", "two colours", "near colour(\"#1e1e2e\") within 3")
        } else if pixels("Image") || pixels("Region") {
            ("Image", "two images", "near golden within 2")
        } else {
            let kind = match &*lp {
                Type::Dur if *rp == Type::Dur => dur(),
                _ if numeric(&lp) => lp.clone(),
                _ => num(),
            };
            self.expect(left, &lp, &kind, "near");
            self.expect(right, &rp, &kind, "near");
            if let Some(w) = within.filter(|w| !self.bare_tolerance(w, std::slice::from_ref(&kind))) {
                self.wants(w, &kind, "near's within");
            }
            return lifted(boolean(), lift);
        };
        self.expect(left, &lp, &opaque(kind), "near");
        self.expect(right, &rp, &opaque(kind), "near");
        let Some(w) = within else {
            return self.error_try(node, format!("{what} have no default tolerance, state one"), hint);
        };
        self.wants(w, &num(), "near's within");
        lifted(boolean(), lift)
    }

    /// A number written out after `within` is in the unit of the two things
    /// compared, which are on the same line.
    fn bare_tolerance(&mut self, within: &Expr, sides: &[Ty]) -> bool {
        let bare = matches!(literal_value(within), Some(Const::Num(_)));
        if !bare || !sides.iter().any(|t| matches!(**t, Type::Quantity(_))) {
            return false;
        }
        self.expr(within);
        true
    }

    fn given(&mut self, node: &Expr, lt: &Ty, rt: &Ty) -> Ty {
        if !matches!(**lt, Type::Dist(_)) {
            let shown = self.pretty(lt);
            return self.error(node, format!("the left side of | must be a distribution, got {shown}"));
        }
        if !is_evidence(rt) {
            let shown = self.pretty(rt);
            return self.error_try(
                node,
                format!("the right side of | must be evidence, got {shown}"),
                "write a condition such as d > 3 on the right side of |",
            );
        }
        lt.clone()
    }

    fn coalesce(&mut self, node: &Expr, lt: &Ty, rt: &Ty) -> Ty {
        let inner = match &**lt {
            Type::Missing => return rt.clone(),
            Type::Opt(inner) => inner,
            _ => {
                let shown = self.pretty(lt);
                let message = format!("the left side of ?? can never be missing, it is {shown}");
                if let ExprKind::Binary(_, left, _) = &node.kind {
                    if let ExprKind::Index(map, key) = &left.kind {
                        if matches!(*widen(&self.resolve(&self.type_at(map))), Type::Map(..)) {
                            let hint = format!("{}.get({}) ?? ...", print::expr(map), print::expr(key));
                            return self.error_try(node, message, hint);
                        }
                    }
                }
                return self.error(node, message);
            }
        };
        match &**rt {
            Type::Missing => return lt.clone(),
            Type::Opt(r) => {
                if self.w.subst.assignable(r, inner) {
                    return lt.clone();
                }
                if self.w.subst.assignable(&widen(r), &widen(inner)) {
                    return opt(widen(inner));
                }
            }
            _ => {
                if self.w.subst.assignable(&widen(rt), inner) {
                    return inner.clone();
                }
                // A default outside the constraint leaves only the base type.
                if self.w.subst.assignable(&widen(rt), &widen(inner)) {
                    self.w.lenient.insert(node.id);
                    return widen(inner);
                }
            }
        }
        if self.w.printed == Some(node.id) {
            return var();
        }
        let (want, have) = (self.pretty(inner), self.pretty(rt));
        self.error(node, format!("?? wants a default of type {want}, got {have}"))
    }

    fn arith(&mut self, node: &Expr, op: BinOp, lt: &Ty, rt: &Ty) -> Ty {
        use BinOp::*;
        if is_num(lt) && is_num(rt) {
            let (a, b, lift) = lift(lt, rt);
            let t = match op {
                Mul => multiply(&a, &b, 1),
                Div => multiply(&a, &b, -1),
                Pow => return self.power(node, &a, &b, lift),
                _ if self.w.subst.assignable(&a, &b) => self.resolve(&a),
                _ => return self.unit_error(node, op, lt, rt),
            };
            return lifted(t, lift);
        }
        match (op, &**lt, &**rt) {
            (Add, Type::Str, Type::Str) => return text(),
            (Add, Type::List(a), Type::List(b)) if self.w.subst.agree(b, a) => return lt.clone(),
            (Add | Sub, Type::Dur, Type::Dur) | (Mul | Div, Type::Dur, Type::Num) | (Mul, Type::Num, Type::Dur) => {
                return dur();
            }
            (Div, Type::Dur, Type::Dur) => return num(),
            _ => {}
        }
        let message = format!("cannot {} {} and {}", op.source(), self.pretty(lt), self.pretty(rt));
        if matches!(**lt, Type::Opt(_)) || matches!(**rt, Type::Opt(_)) {
            return self.error_try(node, message, "give the optional a default first, x ?? 0");
        }
        let timed = **lt == Type::Dur && numeric(rt) || **rt == Type::Dur && numeric(lt);
        if timed {
            return self.error_try(node, message, "d / 1s is a duration as a plain number of seconds");
        }
        if let ExprKind::Binary(_, a, _) = &node.kind {
            let of = if let ExprKind::Name(n) = &a.kind { n } else { "xs" };
            match (op, &**lt, &**rt) {
                (Mul, Type::Str, Type::Num) => return self.error_try(node, message, "\"-\".repeat(3)"),
                (Add, Type::Str, Type::Num) => return self.error_try(node, message, "text + str(n), or \"${n}\" in one"),
                (Add | Sub | Mul | Div | Pow, Type::List(x), _) if numeric(&self.resolve(x)) && (numeric(rt) || lt == rt) => {
                    let hint = format!("Column({of}) {} ... works on every element, and .list() turns it back", op.source());
                    return self.error_try(node, message, hint);
                }
                _ => {}
            }
        }
        self.error(node, message)
    }

    /// A unit is raised along with its number, so the power has to be written
    /// out, and has to leave every unit with a whole power of its own.
    fn power(&mut self, node: &Expr, base: &Ty, exponent: &Ty, lift: bool) -> Ty {
        if !matches!(**exponent, Type::Num) {
            let message = format!("a power is a plain number, got {}", self.pretty(exponent));
            return self.error(node, message);
        }
        if !matches!(**base, Type::Quantity(_)) {
            return lifted(num(), lift);
        }
        let written = match &node.kind {
            ExprKind::Binary(_, _, right) => literal_value(right),
            _ => None,
        };
        let raised = match written {
            Some(Const::Num(n)) => raise(base, n),
            _ => None,
        };
        match raised {
            Some(t) => lifted(t, lift),
            None => {
                let message = format!("cannot raise {} to this power", self.pretty(base));
                self.error_try(node, message, "write the power as a number that leaves whole units, x ** 2")
            }
        }
    }

    fn unit_error(&mut self, node: &Expr, op: BinOp, lt: &Ty, rt: &Ty) -> Ty {
        let (a, b, _) = lift(lt, rt);
        let message = format!("cannot {} {} and {}", op.source(), self.pretty(lt), self.pretty(rt));
        let hint = if *a == Type::Num || *b == Type::Num {
            let unit = if *a == Type::Num { &b } else { &a };
            format!("give the bare number its unit, x as {}", self.pretty(unit))
        } else {
            self.rate_hint(&b, &a)
        };
        self.error_try(node, message, hint)
    }

    fn rate_hint(&self, have: &Ty, want: &Ty) -> String {
        format!("multiply by a rate, let per: {} = ...", self.pretty(&multiply(want, have, -1)))
    }

    /// The type of one side of an operator. A written-out 0 takes the other
    /// side's unit, and so does any number in a constraint, whose unit is
    /// written just before it.
    fn lend_unit(&self, op: BinOp, node: &Expr, t: Ty, peer: &Ty) -> Ty {
        use BinOp::*;
        if *t != Type::Num || !matches!(op, Add | Sub | Rem | Eq | Ne | Lt | Le | Gt | Ge | Coalesce) {
            return t;
        }
        match literal_value(node) {
            Some(Const::Num(n)) if n == 0.0 || self.pure => {}
            _ => return t,
        }
        let peer = if let Type::Opt(x) = &**peer { x.clone() } else { widen(peer) };
        let peer = widen(&element(&peer));
        if matches!(*peer, Type::Quantity(_)) { peer } else { t }
    }

    /// The first place `as` would relabel one unit as another. Giving a bare
    /// number a unit is fine, and so is taking the unit off. `seen` holds the
    /// pairs already looked into, since a type can lead back to itself.
    fn unit_clash(&self, have: &Ty, want: &Ty, seen: &mut Vec<(Ty, Ty)>) -> Option<(Ty, Ty)> {
        if have == want {
            return None;
        }
        if matches!(**have, Type::Rec(..)) || matches!(**want, Type::Rec(..)) {
            let pair = (have.clone(), want.clone());
            if seen.contains(&pair) {
                return None;
            }
            seen.push(pair);
        }
        let (have, want) = (widen(have), widen(want));
        let inner = |t: &Ty| if let Type::Opt(x) = &**t { x.clone() } else { t.clone() };
        match (&*have, &*want) {
            (Type::Quantity(a), Type::Quantity(b)) => (a != b).then(|| (have.clone(), want.clone())),
            (Type::Opt(_), _) | (_, Type::Opt(_)) => self.unit_clash(&inner(&have), &inner(&want), seen),
            (Type::Record(a), Type::Record(b)) => {
                b.fields.iter().find_map(|f| self.unit_clash(&a.get(&f.name)?.ty, &f.ty, seen))
            }
            (Type::List(a), Type::List(b)) | (Type::Col(a), Type::Col(b)) | (Type::Table(a), Type::Table(b)) => {
                self.unit_clash(a, b, seen)
            }
            _ => None,
        }
    }

    /// The literal `missing`, or an optional nothing has been assigned to yet,
    /// which is the same thing.
    fn is_missing(&self, t: &Ty) -> bool {
        match &*self.resolve(t) {
            Type::Missing => true,
            Type::Opt(x) => is_var(x),
            _ => false,
        }
    }

    fn equality(&mut self, node: &Expr, lt: &Ty, rt: &Ty) -> Ty {
        let (lp, rp, lift) = lift(lt, rt);
        if lift {
            if self.is_missing(&lp) || self.is_missing(&rp) {
                return self.error(node, "cannot compare a distribution with missing");
            }
            if self.w.subst.agree(&lp, &rp) {
                return dist(boolean());
            }
        } else if self.is_missing(lt) || self.is_missing(rt) {
            let other = if self.is_missing(lt) { rt } else { lt };
            if matches!(**other, Type::Opt(_)) || self.is_missing(other) {
                return boolean();
            }
            let shown = self.pretty(other);
            return self.error(node, format!("{shown} can never be missing"));
        } else if is_handle(lt, PICTURES) && is_handle(rt, PICTURES) {
            return self.error_try(node, "two images do not compare with ==", "a near b within 0");
        } else if self.w.subst.comparable(lt, rt) {
            return boolean();
        }
        let (a, b) = (self.pretty(lt), self.pretty(rt));
        self.error(node, format!("cannot compare {a} and {b}"))
    }

    fn ordering(&mut self, node: &Expr, op: BinOp, lt: &Ty, rt: &Ty) -> Ty {
        if is_num(lt) && is_num(rt) {
            let (a, b, lift) = lift(lt, rt);
            if !self.w.subst.assignable(&a, &b) {
                return self.unit_error(node, op, lt, rt);
            }
            return lifted(boolean(), lift);
        }
        let (a, b) = (self.pretty(lt), self.pretty(rt));
        if lt != rt || !matches!(**lt, Type::Tuple(_) | Type::Str | Type::Dur | Type::Param(..)) {
            let message = format!("cannot compare {a} and {b}");
            if matches!(**lt, Type::Bool) && is_num(rt) {
                return self.error_try(node, message, "a < b and b < c");
            }
            return self.error(node, message);
        }
        if orderable(lt) {
            return boolean();
        }
        let message = format!("{a} has no order, so it cannot be compared");
        if matches!(**lt, Type::Param(..)) {
            return self.error_try(node, message, format!("declare it [{a}: ord]"));
        }
        self.error(node, message)
    }

    fn collapse(&mut self, node: &Expr, lt: &Ty, rt: &Ty) -> Ty {
        if **rt != Type::Num {
            return self.error(node, "the right side of @ must be a number between 0 and 1");
        }
        let seen = |t: &Ty| is_handle(t, &["Region", "Clip"]);
        if **lt == Type::Bool || seen(lt) || is_evidence(lt) {
            return boolean();
        }
        let shown = self.pretty(lt);
        match &**lt {
            Type::List(x) if seen(x) => lt.clone(),
            Type::Dist(_) => {
                self.error_try(node, format!("@ wants evidence, got {shown}"), "compare first, (d > 3) @ 0.9")
            }
            _ => self.error(node, format!("@ wants evidence on its left, got {shown}")),
        }
    }

    fn contains(&mut self, node: &Expr, lt: &Ty, rt: &Ty) -> Ty {
        let at = detached(node);
        match &**rt {
            Type::List(x) => self.expect(&at, lt, x, "'in'"),
            Type::Map(x, _) => {
                self.expect(&at, lt, x, "'in'");
                self.keyable(node.into(), x, "map key");
            }
            Type::Set(x) => {
                self.expect(&at, lt, x, "'in'");
                self.keyable(node.into(), x, "set element");
            }
            Type::Str | Type::Record(_) => self.expect(&at, lt, &text(), "'in'"),
            Type::Opaque(n) if MEDIA.contains(&&**n) => {
                self.reach("Model", node.into());
                self.films(node, rt);
                self.expect(&at, lt, &text(), "'in'");
                // A word in a recording is an exact match, and a thing in a
                // picture is a guess.
                if !matches!(&**n, "Audio" | "Transcript") {
                    return dist(boolean());
                }
            }
            _ => {
                let shown = self.pretty(rt);
                return self.error(node, format!("'in' cannot search {shown}"));
            }
        }
        boolean()
    }

    /// A bound is a promise the body already relied on, so it is judged once
    /// the arguments have said what each parameter stands for.
    pub(crate) fn check_bounds(&mut self, node: &Expr, f: &FnType) {
        let mut found: Vec<u32> = Vec::new();
        for p in &f.params {
            self.bounded(p, &mut found);
        }
        for id in found {
            let got = self.resolve(&Rc::new(Type::Var(id)));
            if let Some(name) = self.w.written.get(&id).cloned() {
                let written = match &*got {
                    Type::Lit(_) | Type::Var(_) => true,
                    Type::Param(p, _) => {
                        let scope = self.w.tyvars.iter().rev().find(|s| s.types.contains_key(p));
                        scope.is_some_and(|s| s.written.contains(p))
                    }
                    _ => false,
                };
                if !written {
                    let shown = self.pretty(&got);
                    self.error(node, format!("{name} wants one written-out string, got {shown}"));
                }
            } else if let Some(name) = self.w.nums.get(&id).cloned() {
                let holds = match &*got {
                    Type::List(x) | Type::Col(x) => {
                        let x = widen(&self.resolve(x));
                        numeric(&x) || is_var(&x)
                    }
                    Type::Var(_) => true,
                    Type::Param(p, _) => {
                        let scope = self.w.tyvars.iter().rev().find(|s| s.types.contains_key(p));
                        scope.is_some_and(|s| s.nums.contains(p))
                    }
                    _ => false,
                };
                if !holds {
                    let shown = self.pretty(&got);
                    // The caller wrote an argument, and never the type parameter.
                    let var = Rc::new(Type::Var(id));
                    let at = f.params.iter().position(|p| *p == var || any_inner(p, &mut |x| *x == var));
                    let what = at.and_then(|i| f.meta.names.get(i)).filter(|n| !n.is_empty()).unwrap_or(&name);
                    self.error(node, format!("{what} wants num[] or Column[num], got {shown}"));
                }
            } else if !orderable(&got) {
                let name = self.w.ordered[&id].clone();
                let shown = self.pretty(&got);
                self.error(node, format!("{name} must have an order, and {shown} has none"));
            }
        }
    }

    fn bounded(&self, t: &Ty, out: &mut Vec<u32>) {
        if let Type::Var(id) = &**t {
            if [&self.w.ordered, &self.w.written, &self.w.nums].iter().any(|b| b.contains_key(id)) && !out.contains(id) {
                out.push(*id);
            }
        }
        any_inner(t, &mut |x| {
            self.bounded(x, out);
            false
        });
    }

    /// What a schema names, as in `photo.ask(Receipt)`. A derive gives a type a
    /// module of its own functions, and the type is still meant here.
    pub(crate) fn type_argument(&mut self, node: &Expr) -> Option<Ty> {
        let ExprKind::Name(name) = &node.kind else { return None };
        if self.lookup(name).is_some_and(|b| !matches!(*b.ty, Type::Module(_))) {
            return None;
        }
        if let Some(def) = self.types.get(name).cloned() {
            if !def.tyvars.is_empty() {
                return None;
            }
            self.occurs(node.into(), name, &def.ty, def.site, OccKind::Type);
            return Some(open_type(&def.ty));
        }
        crate::annotate::builtin_type(name)
    }

    pub(crate) fn drop_args(&mut self, args: &Args) {
        for a in args.positional.iter().chain(args.named.iter().map(|(_, v)| v)) {
            // Only the call could have said what its parameters are.
            let waiting = matches!(&a.kind, ExprKind::Fn(f) if f.params.iter().any(|p| p.ty.is_none()));
            if !waiting {
                self.expr(a);
            }
        }
    }

    pub(crate) fn value_call(&mut self, node: &Expr, t: &Ty, args: &Args) -> Ty {
        self.callee(node, Callee::Value);
        self.apply(node, t, args, None)
    }
}

/// The type a hole beside an operator would have to be.
fn operand(op: BinOp, peer: &Ty, expected: Option<&Ty>) -> Option<Ty> {
    use BinOp::*;
    match op {
        And | Or => Some(boolean()),
        At => Some(num()),
        Add | Sub | Mul | Div | Rem | Eq | Ne | Lt | Le | Gt | Ge if !is_var(peer) => Some(peer.clone()),
        Add | Sub | Mul | Div | Rem | Eq | Ne | Lt | Le | Gt | Ge | Coalesce => expected.cloned(),
        _ => None,
    }
}

/// A node to report at whose own shape says nothing about the value.
fn detached(node: &Expr) -> Expr {
    Expr { id: node.id, pos: node.pos, kind: ExprKind::Missing }
}
