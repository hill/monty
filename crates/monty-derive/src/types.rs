//! What a type amounts to, once its aliases are opened up. A derive reads
//! types out of one file's tree, so a name from another package stays opaque.

use monty_syntax::ast::*;
use monty_syntax::format::{number, string, type_source};
use monty_syntax::{Error, Result};
use std::collections::HashMap;

/// Deep enough for any type a person writes, and an end to one that holds
/// itself.
const DEPTH: usize = 32;

pub struct Types<'a> {
    declared: HashMap<&'a str, (&'a [String], &'a TypeExpr)>,
    /// The packages the file uses, by the name it gives them.
    pub uses: HashMap<&'a str, &'a str>,
}

/// The head of a type, with every alias in front of it resolved.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Num,
    Str,
    Bool,
    Dur,
    Json,
    Nil,
    Choice(Vec<Lit>),
    List(TypeExpr),
    Stream(TypeExpr),
    Tuple(Vec<TypeExpr>),
    Opt(TypeExpr),
    Record(Vec<TypeField>),
    /// The shape under the constraints, and the constraints.
    Refined(Box<Shape>, Vec<Expr>),
    /// A type of another package.
    Foreign(String),
    /// A handle, a function, a distribution or a picture.
    Opaque(String),
}

impl Shape {
    pub fn base(&self) -> &Shape {
        match self {
            Shape::Refined(base, _) => base.base(),
            s => s,
        }
    }

    pub fn preds(&self) -> &[Expr] {
        match self {
            Shape::Refined(_, preds) => preds,
            _ => &[],
        }
    }

    /// The kind of a literal choice, spelt as the kind of any other text.
    pub fn kind(&self) -> &'static str {
        match self.base() {
            Shape::Num => "num",
            Shape::Str => "str",
            Shape::Bool => "bool",
            Shape::Dur => "dur",
            Shape::Choice(lits) => match lits.first() {
                Some(Lit::Num(_)) => "num",
                Some(Lit::Bool(_)) => "bool",
                Some(Lit::Dur(_)) => "dur",
                _ => "str",
            },
            _ => "json",
        }
    }
}

impl<'a> Types<'a> {
    pub fn of(program: &'a Block) -> Self {
        let mut out = Types { declared: HashMap::new(), uses: HashMap::new() };
        for s in program {
            match &s.kind {
                StmtKind::Type { name, tyvars, ty } => {
                    out.declared.insert(name, (tyvars, ty));
                }
                StmtKind::Use { path, alias } => {
                    out.uses.insert(alias, path);
                }
                _ => {}
            }
        }
        out
    }

    /// The name of a type this file declares, when it stands for a record.
    pub fn record_name<'t>(&self, ty: &'t TypeExpr) -> Option<&'t str> {
        let TypeExpr::Named(name, _) = ty else { return None };
        let record = matches!(self.shape(ty, 0).ok()?.base(), Shape::Record(_));
        (record && self.declared.contains_key(name.as_str())).then_some(name)
    }

    /// `line` is where to point when the type makes no sense.
    pub fn shape(&self, ty: &TypeExpr, line: u32) -> Result<Shape> {
        self.open(ty, line, 0)
    }

    fn open(&self, ty: &TypeExpr, line: u32, depth: usize) -> Result<Shape> {
        if depth > DEPTH {
            return Err(Error::new(format!("{} never ends", type_source(ty)), line));
        }
        let next = |t: &TypeExpr| self.open(t, line, depth + 1);
        Ok(match ty {
            TypeExpr::Named(name, _) => match (name.as_str(), self.declared.get(name.as_str())) {
                (_, Some(([], inner))) => next(inner)?,
                ("num", _) => Shape::Num,
                ("str", _) => Shape::Str,
                ("bool", _) => Shape::Bool,
                ("dur", _) => Shape::Dur,
                ("Json", _) => Shape::Json,
                ("nil", _) => Shape::Nil,
                _ if name.contains('.') => Shape::Foreign(name.clone()),
                _ => Shape::Opaque(name.clone()),
            },
            TypeExpr::App(name, args, _) => match (name.as_str(), self.declared.get(name.as_str())) {
                (_, Some((vars, inner))) if vars.len() == args.len() => {
                    let given: HashMap<&str, &TypeExpr> = vars.iter().map(String::as_str).zip(args).collect();
                    next(&replace(inner, &given))?
                }
                ("list", _) if args.len() == 1 => Shape::List(args[0].clone()),
                ("Stream", _) if args.len() == 1 => Shape::Stream(args[0].clone()),
                _ if name.contains('.') => Shape::Foreign(type_source(ty)),
                _ => Shape::Opaque(type_source(ty)),
            },
            TypeExpr::Quantity(_) => Shape::Num,
            TypeExpr::List(inner) => Shape::List((**inner).clone()),
            TypeExpr::Opt(inner) => match next(inner)? {
                already @ Shape::Opt(_) => already,
                _ => Shape::Opt((**inner).clone()),
            },
            TypeExpr::Tuple(parts) => Shape::Tuple(parts.clone()),
            TypeExpr::Fn(..) => Shape::Opaque(type_source(ty)),
            TypeExpr::Record(fields) => Shape::Record(fields.clone()),
            TypeExpr::Lit(lit) => Shape::Choice(vec![lit.clone()]),
            TypeExpr::Union(lits) => Shape::Choice(lits.clone()),
            TypeExpr::Refined(base, pred) => refined(next(base)?, vec![(**pred).clone()]),
            TypeExpr::And(a, b) => join(next(a)?, next(b)?, line)?,
        })
    }
}

fn refined(base: Shape, mut preds: Vec<Expr>) -> Shape {
    match base {
        Shape::Refined(base, mut first) => {
            first.append(&mut preds);
            Shape::Refined(base, first)
        }
        base => Shape::Refined(Box::new(base), preds),
    }
}

fn join(a: Shape, b: Shape, line: u32) -> Result<Shape> {
    Ok(match (a, b) {
        (Shape::Record(mut fields), Shape::Record(more)) => {
            for f in more {
                match fields.iter_mut().find(|g| g.name == f.name) {
                    Some(g) if g.ty == f.ty => g.default = g.default.take().or(f.default),
                    Some(g) => {
                        let both = TypeExpr::And(Box::new(g.ty.clone()), Box::new(f.ty));
                        *g = TypeField { name: f.name, ty: both, default: g.default.take().or(f.default) };
                    }
                    None => fields.push(f),
                }
            }
            Shape::Record(fields)
        }
        (Shape::Refined(a, preds), b) => refined(join(*a, b, line)?, preds),
        (a, Shape::Refined(b, preds)) => refined(join(a, *b, line)?, preds),
        (a, b) if a == b => a,
        (Shape::Choice(some), Shape::Choice(others)) => {
            Shape::Choice(some.into_iter().filter(|l| others.contains(l)).collect())
        }
        (Shape::Choice(some), _) | (_, Shape::Choice(some)) => Shape::Choice(some),
        _ => return Err(Error::new("these two types share no value, so & leaves nothing", line)),
    })
}

fn replace(ty: &TypeExpr, given: &HashMap<&str, &TypeExpr>) -> TypeExpr {
    let go = |t: &TypeExpr| Box::new(replace(t, given));
    let all = |ts: &[TypeExpr]| ts.iter().map(|t| replace(t, given)).collect();
    match ty {
        TypeExpr::Named(name, _) => given.get(name.as_str()).map_or_else(|| ty.clone(), |t| (*t).clone()),
        TypeExpr::App(name, args, pos) => TypeExpr::App(name.clone(), all(args), *pos),
        TypeExpr::List(t) => TypeExpr::List(go(t)),
        TypeExpr::Opt(t) => TypeExpr::Opt(go(t)),
        TypeExpr::Tuple(ts) => TypeExpr::Tuple(all(ts)),
        TypeExpr::Fn(ps, r) => TypeExpr::Fn(all(ps), go(r)),
        TypeExpr::Record(fields) => TypeExpr::Record(
            fields.iter().map(|f| TypeField { ty: replace(&f.ty, given), ..f.clone() }).collect(),
        ),
        TypeExpr::Refined(t, pred) => TypeExpr::Refined(go(t), pred.clone()),
        TypeExpr::And(a, b) => TypeExpr::And(go(a), go(b)),
        TypeExpr::Lit(_) | TypeExpr::Union(_) | TypeExpr::Quantity(_) => ty.clone(),
    }
}

/// How the value of a field reads out of text: `num`, `str?`, `bool[]`.
pub fn kind_of(types: &Types, ty: &TypeExpr, defaulted: bool, line: u32) -> Result<String> {
    let mut shape = types.shape(ty, line)?;
    let mut optional = defaulted;
    if let Shape::Opt(inner) = &shape {
        optional = true;
        shape = types.shape(inner, line)?;
    }
    let mark = if optional { "?" } else { "" };
    if let Shape::List(inner) = shape.base() {
        let inner = types.shape(inner, line)?;
        if inner.kind() != "json" {
            return Ok(format!("{}[]{mark}", inner.kind()));
        }
    }
    Ok(format!("{}{mark}", shape.kind()))
}

/// The first part of a type that no text and no JSON can carry.
pub fn unwritable(types: &Types, ty: &TypeExpr, line: u32) -> Result<Option<String>> {
    unwritable_within(types, ty, line, 0, &mut Followed::default())
}

/// The names one search has been through, since a type can lead back to itself.
#[derive(Default)]
struct Followed {
    done: Vec<String>,
    /// The names around the present one, and how many records were around each.
    open: Vec<(String, usize)>,
}

fn unwritable_within(
    types: &Types,
    ty: &TypeExpr,
    line: u32,
    records: usize,
    followed: &mut Followed,
) -> Result<Option<String>> {
    let name = matches!(ty, TypeExpr::Named(..) | TypeExpr::App(..)).then(|| type_source(ty));
    if let Some(name) = &name {
        if followed.done.contains(name) {
            return Ok(None);
        }
        // A schema goes round by naming a record, and nothing else has a name
        // in one.
        if let Some((_, before)) = followed.open.iter().find(|(n, _)| n == name) {
            return Ok((*before == records).then(|| name.clone()));
        }
        followed.open.push((name.clone(), records));
    }
    let mut next = |t: &TypeExpr, records: usize| unwritable_within(types, t, line, records, followed);
    let bad = match types.shape(ty, line)?.base() {
        Shape::Opaque(name) => Some(name.clone()),
        Shape::Stream(_) | Shape::Tuple(_) | Shape::Nil => Some(type_source(ty)),
        Shape::Opt(t) | Shape::List(t) => next(t, records)?,
        Shape::Record(fields) => {
            let mut bad = None;
            for f in fields {
                bad = next(&f.ty, records + 1)?;
                if bad.is_some() {
                    break;
                }
            }
            bad
        }
        _ => None,
    };
    if name.is_some() {
        followed.done.extend(followed.open.pop().map(|(n, _)| n));
    }
    Ok(bad)
}

pub fn literal(lit: &Lit) -> String {
    match lit {
        Lit::Num(n) => number(*n),
        Lit::Dur(n) => format!("{}s", number(*n)),
        Lit::Str(s) => string(s),
        Lit::Bool(b) => b.to_string(),
    }
}

/// Every package-qualified name a type mentions.
pub fn packages<'t>(ty: &'t TypeExpr, out: &mut Vec<&'t str>) {
    let mut name = |n: &'t str| {
        if let Some((package, _)) = n.split_once('.') {
            out.push(package);
        }
    };
    match ty {
        TypeExpr::Named(n, _) => name(n),
        TypeExpr::App(n, args, _) => {
            name(n);
            args.iter().for_each(|t| packages(t, out));
        }
        TypeExpr::List(t) | TypeExpr::Opt(t) | TypeExpr::Refined(t, _) => packages(t, out),
        TypeExpr::Tuple(ts) => ts.iter().for_each(|t| packages(t, out)),
        TypeExpr::Fn(ps, r) => {
            ps.iter().for_each(|t| packages(t, out));
            packages(r, out);
        }
        TypeExpr::Record(fields) => fields.iter().for_each(|f| packages(&f.ty, out)),
        TypeExpr::And(a, b) => {
            packages(a, out);
            packages(b, out);
        }
        TypeExpr::Lit(_) | TypeExpr::Union(_) | TypeExpr::Quantity(_) => {}
    }
}

/// What a constraint says about the edges of a value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bounds {
    pub low: Option<f64>,
    pub low_open: bool,
    pub high: Option<f64>,
    pub high_open: bool,
    pub whole: bool,
}

/// What of a value a bound is on.
#[derive(Clone, Copy, PartialEq)]
pub enum Of {
    It,
    Len,
}

fn is_it(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Name(n) if n == "it")
}

fn is_of(e: &Expr, of: Of) -> bool {
    match (&e.kind, of) {
        (_, Of::It) => is_it(e),
        (ExprKind::Call(f, args), Of::Len) => {
            matches!(&f.kind, ExprKind::Name(n) if n == "len") && matches!(args.positional.as_slice(), [x] if is_it(x))
        }
        _ => false,
    }
}

fn constant(e: &Expr) -> Option<f64> {
    match &e.kind {
        ExprKind::Num(n) | ExprKind::Dur(n) => Some(*n),
        ExprKind::Unary(UnOp::Neg, x) => constant(x).map(|n| -n),
        _ => None,
    }
}

/// `it == floor(it)`, `it == round(it)` or `it % 1 == 0`.
fn says_whole(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Name(n), ExprKind::Call(f, args)) => {
            n == "it"
                && matches!(&f.kind, ExprKind::Name(n) if n == "floor" || n == "round")
                && matches!(args.positional.as_slice(), [x] if is_it(x))
        }
        (ExprKind::Binary(BinOp::Rem, x, one), ExprKind::Num(zero)) => {
            is_it(x) && *zero == 0.0 && constant(one).is_some_and(|n| n.fract() == 0.0)
        }
        _ => false,
    }
}

impl Bounds {
    pub fn read(preds: &[Expr], of: Of) -> Bounds {
        let mut out = Bounds::default();
        preds.iter().for_each(|p| out.narrow(p, of));
        out
    }

    fn narrow(&mut self, pred: &Expr, of: Of) {
        let ExprKind::Binary(op, a, b) = &pred.kind else { return };
        if *op == BinOp::And {
            self.narrow(a, of);
            self.narrow(b, of);
            return;
        }
        if *op == BinOp::Eq && (says_whole(a, b) || says_whole(b, a)) {
            self.whole = true;
            return;
        }
        let (op, edge) = match () {
            _ if is_of(a, of) => (*op, constant(b)),
            _ if is_of(b, of) => (flipped(*op), constant(a)),
            _ => return,
        };
        let Some(edge) = edge else { return };
        if matches!(op, BinOp::Ge | BinOp::Gt | BinOp::Eq) && self.low.is_none_or(|low| edge >= low) {
            (self.low, self.low_open) = (Some(edge), op == BinOp::Gt);
        }
        if matches!(op, BinOp::Le | BinOp::Lt | BinOp::Eq) && self.high.is_none_or(|high| edge <= high) {
            (self.high, self.high_open) = (Some(edge), op == BinOp::Lt);
        }
    }

    /// The whole numbers that fit, given how far to reach past an open side.
    pub fn whole_range(&self, low: f64, reach: f64) -> (f64, f64) {
        let least = self.low.map(|n| if self.low_open { n.floor() + 1.0 } else { n.ceil() });
        let most = self.high.map(|n| if self.high_open { n.ceil() - 1.0 } else { n.floor() });
        match (least, most) {
            (Some(a), Some(b)) => (a, b.max(a)),
            (Some(a), None) => (a, a + reach),
            (None, Some(b)) => (low.min(b), b),
            (None, None) => (low, low + reach),
        }
    }
}

fn flipped(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        op => op,
    }
}

impl Bounds {
    /// The same bounds on a count, where `> 2` is `>= 3`.
    pub fn closed(&self) -> Bounds {
        Bounds {
            low: self.low.map(|n| if self.low_open { n.floor() + 1.0 } else { n.ceil() }),
            high: self.high.map(|n| if self.high_open { n.ceil() - 1.0 } else { n.floor() }),
            low_open: false,
            high_open: false,
            whole: true,
        }
    }
}
