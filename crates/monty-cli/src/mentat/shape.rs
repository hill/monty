//! A definition's syntax with its layout left out. One walk over the tree
//! gives both the address of every expression and the form that fingerprints
//! are taken of, so the two always agree about what is inside what.

use monty_check::print::shortest;
use monty_syntax::ast::*;
use std::collections::HashMap;

pub type Site = (u32, u32);

pub enum Shape {
    Nothing,
    Text(String),
    List(Vec<Shape>),
    Node { tag: &'static str, id: Option<NodeId>, fields: Vec<(&'static str, Shape)> },
    /// A mention of a value or a type, which the checker has looked up.
    Name(String, Site),
    /// The place that gives a name its meaning.
    Bind(Site),
}

use Shape::{Bind, List, Name, Node, Nothing, Text};

/// A field with no name of its own, whose parts are addressed as if they sat
/// in the node around it.
const PLAIN: &str = "";

fn node(tag: &'static str, fields: Vec<(&'static str, Shape)>) -> Shape {
    Node { tag, id: None, fields }
}

fn text(s: impl Into<String>) -> Shape {
    Text(s.into())
}

fn site(pos: Pos) -> Site {
    (pos.line, pos.col)
}

fn maybe<T>(x: Option<&T>, f: impl Fn(&T) -> Shape) -> Shape {
    x.map_or(Nothing, f)
}

fn list<T>(xs: &[T], f: impl Fn(&T) -> Shape) -> Shape {
    List(xs.iter().map(f).collect())
}

/// Writes down where every expression is, by its id.
pub fn addresses(shape: &Shape, path: &str, out: &mut HashMap<NodeId, String>) {
    match shape {
        Node { id, fields, .. } => {
            out.extend(id.map(|id| (id, path.to_string())));
            for (name, field) in fields {
                let below = if *name == PLAIN { path.to_string() } else { format!("{path}/{name}") };
                addresses(field, &below, out);
            }
        }
        List(items) => items.iter().enumerate().for_each(|(i, x)| addresses(x, &format!("{path}/{i}"), out)),
        _ => {}
    }
}

// ── statements ─────────────────────────────────────────────────────────

fn block(body: &[Stmt]) -> Shape {
    list(body, stmt)
}

pub fn stmt(s: &Stmt) -> Shape {
    let fields = match &s.kind {
        StmtKind::Let { ty, value, .. } => {
            return node("let", vec![
                ("ann", maybe(ty.as_ref(), type_expr)),
                ("value", expr(value)),
                (PLAIN, Bind(site(s.pos))),
            ])
        }
        StmtKind::LetPattern { pattern: p, value } => {
            return node("let-pattern", vec![("pattern", pattern(p)), ("value", expr(value))])
        }
        StmtKind::LetPair { second_col, value, .. } => {
            return node("let-pair", vec![
                ("value", expr(value)),
                (PLAIN, Bind(site(s.pos))),
                (PLAIN, Bind((s.pos.line, *second_col))),
            ])
        }
        StmtKind::Assign { target, value } => {
            return node("assign", vec![("target", expr(target)), ("value", expr(value))])
        }
        StmtKind::Fn(f) => {
            return node("fn", vec![
                (PLAIN, Bind(site(f.sig.pos))),
                ("attrs", attributes(&s.attrs)),
                (PLAIN, head(&f.sig, false)),
                ("body", block(&f.body)),
            ])
        }
        StmtKind::Type { tyvars, ty, .. } => {
            return node("type", vec![
                ("attrs", attributes(&s.attrs)),
                (PLAIN, text(tyvars.join(","))),
                ("type", type_expr(ty)),
            ])
        }
        StmtKind::Service(def) => {
            let ops = def.ops.iter().map(|op| {
                let attrs = attributes(&op.attrs);
                node("op", vec![(PLAIN, text(&op.name)), ("attrs", attrs), (PLAIN, head(op, true))])
            });
            let default = maybe(def.default.as_ref(), |l| Name(l.clone(), (0, 0)));
            return node("service", vec![
                ("attrs", attributes(&s.attrs)),
                (PLAIN, default),
                ("ops", List(ops.collect())),
            ])
        }
        StmtKind::Layer(def) => {
            return node("layer", vec![
                (PLAIN, Name(def.service.clone(), (0, 0))),
                ("params", list(&def.params, |p| param(p, false))),
                ("state", block(&def.state)),
                ("ops", list(&def.ops, |op| {
                    node("op", vec![
                        (PLAIN, text(&op.sig.name)),
                        (PLAIN, head(&op.sig, false)),
                        ("body", block(&op.body)),
                    ])
                })),
            ])
        }
        StmtKind::If { cond, then, other } => {
            vec![("cond", expr(cond)), ("then", block(then)), ("other", maybe(other.as_ref(), |b| block(b)))]
        }
        StmtKind::For { target, iter, body } => {
            vec![("iterable", expr(iter)), ("target", pattern(target)), ("body", block(body))]
        }
        StmtKind::While { cond, body } => vec![("cond", expr(cond)), ("body", block(body))],
        StmtKind::Break => return text("break"),
        StmtKind::Continue => return text("continue"),
        StmtKind::Return(value) => return node("return", vec![("value", maybe(value.as_ref(), expr))]),
        StmtKind::Yield(value) => return node("yield", vec![("value", expr(value))]),
        StmtKind::Test { cases, body, .. } => {
            return node("test", vec![
                ("cases", maybe(cases.as_ref(), |(_, e)| expr(e))),
                ("target", maybe(cases.as_ref(), |(p, _)| pattern(p))),
                ("body", block(body)),
            ])
        }
        StmtKind::Before(body) => return node("before", vec![("body", block(body))]),
        StmtKind::After(body) => return node("after", vec![("body", block(body))]),
        StmtKind::Assert(e) => return node("assert", vec![("expr", expr(e))]),
        StmtKind::AssertFails(body) => return node("assert-fails", vec![("body", block(body))]),
        StmtKind::NativeType { .. } => return text("native-type"),
        StmtKind::NativeFn(sig) => return node("native-fn", vec![(PLAIN, head(sig, false))]),
        StmtKind::Foreign { lib, .. } => return text(lib),
        StmtKind::Expr(e) => return node("expr", vec![("expr", expr(e))]),
        // An import means whatever is reached through it, and a derived module
        // means the attribute it came from.
        StmtKind::Use { .. } | StmtKind::Module { .. } => return Nothing,
    };
    let tag = match &s.kind {
        StmtKind::If { .. } => "if",
        StmtKind::For { .. } => "for",
        _ => "while",
    };
    node(tag, fields)
}

/// One declaration of a `foreign` block.
pub fn foreign(lib: &str, decl: &ForeignDecl) -> Shape {
    let fields = |fs: &[(String, CType)]| fs.iter().map(|(n, t)| format!("{n}: {t:?}")).collect::<Vec<_>>().join(", ");
    match decl {
        ForeignDecl::Struct { fields: fs, .. } => text(format!("struct {}", fields(fs))),
        ForeignDecl::Fn { params, ret, .. } => text(format!("{lib} fn({}) -> {ret:?}", fields(params))),
    }
}

fn attributes(attrs: &[Attribute]) -> Shape {
    list(attrs, |a| node("attribute", vec![(PLAIN, text(&a.name)), ("args", list(&a.args, expr)), ("named", pairs(&a.named))]))
}

/// Everything in a signature but its name. The names of an operation's
/// parameters are part of it, because every layer has to use them.
fn head(sig: &Signature, named: bool) -> Shape {
    let bounds: Vec<String> = sig.tyvars.bounds.iter().map(|(v, b)| format!("{v}: {b}")).collect();
    node("signature", vec![
        (PLAIN, text(sig.tyvars.names.join(","))),
        (PLAIN, text(bounds.join(","))),
        ("params", list(&sig.params, |p| param(p, named))),
        ("ret", maybe(sig.ret.as_ref(), type_expr)),
        (PLAIN, maybe(sig.needs.as_ref(), |ns| list(ns, |(n, pos)| Name(n.clone(), site(*pos))))),
    ])
}

fn param(p: &Param, named: bool) -> Shape {
    node("param", vec![
        (PLAIN, if named { text(&p.name) } else { Nothing }),
        ("ann", maybe(p.ty.as_ref(), type_expr)),
        ("default", maybe(p.default.as_ref(), expr)),
        ("pattern", maybe(p.pattern.as_ref(), pattern)),
        (PLAIN, if p.pattern.is_some() { Nothing } else { Bind(site(p.pos)) }),
    ])
}

// ── patterns and types ─────────────────────────────────────────────────

fn literal(lit: &Lit) -> Shape {
    match lit {
        Lit::Num(n) => text(format!("num {}", shortest(*n))),
        Lit::Dur(n) => text(format!("dur {}", shortest(*n))),
        Lit::Str(s) => text(format!("str {s}")),
        Lit::Bool(b) => text(format!("bool {b}")),
    }
}

fn pattern(p: &Pattern) -> Shape {
    let rest = |r: &Option<Rest>| maybe(r.as_ref(), |r| Bind(site(r.pos)));
    match &p.kind {
        PatternKind::Wild => text("_"),
        PatternKind::Missing => text("missing"),
        PatternKind::Bind(_) => Bind(site(p.pos)),
        PatternKind::Lit(lit) => literal(lit),
        PatternKind::Or(options) => node("or", vec![("options", list(options, pattern))]),
        PatternKind::Record(fields, r) => {
            let fields = list(fields, |(n, p)| node("field", vec![(PLAIN, text(n)), ("1", pattern(p))]));
            node("record", vec![("fields", fields), ("rest", rest(r))])
        }
        PatternKind::List(items, r) => node("list", vec![("items", list(items, pattern)), ("rest", rest(r))]),
        PatternKind::Tuple(items) => node("tuple", vec![("items", list(items, pattern))]),
    }
}

fn type_expr(t: &TypeExpr) -> Shape {
    let boxed = |tag, x: &TypeExpr| node(tag, vec![(PLAIN, type_expr(x))]);
    match t {
        TypeExpr::Named(name, pos) => Name(name.clone(), site(*pos)),
        TypeExpr::App(name, args, pos) => {
            node("apply", vec![(PLAIN, Name(name.clone(), site(*pos))), ("args", list(args, type_expr))])
        }
        TypeExpr::Quantity(units) => {
            let mut units: Vec<String> = units.iter().map(|(u, p)| format!("{u}^{p}")).collect();
            units.sort();
            text(format!("num[{}]", units.join("*")))
        }
        TypeExpr::List(x) => boxed("list", x),
        TypeExpr::Opt(x) => boxed("optional", x),
        TypeExpr::Tuple(parts) => node("tuple", vec![("parts", list(parts, type_expr))]),
        TypeExpr::Fn(params, ret) => node("fn", vec![("params", list(params, type_expr)), ("ret", type_expr(ret))]),
        TypeExpr::Record(fields) => {
            let field = |f: &TypeField| {
                node("field", vec![(PLAIN, text(&f.name)), ("1", type_expr(&f.ty)), (PLAIN, maybe(f.default.as_ref(), literal))])
            };
            node("record", vec![("fields", list(fields, field))])
        }
        TypeExpr::Lit(lit) => literal(lit),
        TypeExpr::Union(lits) => node("union", vec![("members", list(lits, literal))]),
        TypeExpr::Refined(base, pred) => node("where", vec![("base", type_expr(base)), ("pred", expr(pred))]),
        TypeExpr::And(a, b) => node("and", vec![("left", type_expr(a)), ("right", type_expr(b))]),
    }
}

// ── expressions ────────────────────────────────────────────────────────

fn pairs(named: &[(String, Expr)]) -> Shape {
    list(named, |(n, e)| node("pair", vec![(PLAIN, text(n)), ("1", expr(e))]))
}

fn axis(a: &Axis) -> Shape {
    let end = |e: &Option<Expr>| maybe(e.as_ref(), expr);
    match a {
        Axis::At(e) => expr(e),
        Axis::Span(a, b) => node("span", vec![("start", end(a)), ("stop", end(b))]),
    }
}

pub fn expr(e: &Expr) -> Shape {
    let end = |e: &Option<Box<Expr>>| maybe(e.as_ref(), |e| expr(e));
    let (tag, fields) = match &e.kind {
        ExprKind::Num(n) => ("num", vec![(PLAIN, text(shortest(*n)))]),
        ExprKind::Dur(n) => ("dur", vec![(PLAIN, text(shortest(*n)))]),
        ExprKind::Str(s) => ("str", vec![(PLAIN, text(s))]),
        ExprKind::Bool(b) => ("bool", vec![(PLAIN, text(b.to_string()))]),
        ExprKind::Missing => ("missing", vec![]),
        ExprKind::Hole => ("hole", vec![]),
        ExprKind::Name(name) => ("name", vec![(PLAIN, Name(name.clone(), site(e.pos)))]),
        ExprKind::FString(parts) => {
            let part = |p: &FPart| match p {
                FPart::Text(t) => text(t),
                FPart::Expr(e) => node("part", vec![("1", expr(e))]),
            };
            ("f-string", vec![("parts", list(parts, part))])
        }
        ExprKind::Fn(f) => ("fn", vec![
            ("params", list(&f.params, |p| param(p, false))),
            ("ret", maybe(f.ret.as_ref(), type_expr)),
            ("body", block(&f.body)),
        ]),
        ExprKind::List(items) => ("list", vec![("items", list(items, expr))]),
        ExprKind::Tuple(items) => ("tuple", vec![("items", list(items, expr))]),
        ExprKind::Record(items) => {
            let item = |i: &RecordItem| match i {
                RecordItem::Field(n, e) => node("field", vec![(PLAIN, text(n)), ("1", expr(e))]),
                RecordItem::Spread(e) => node("spread", vec![("1", expr(e))]),
            };
            ("record", vec![("fields", list(items, item))])
        }
        ExprKind::Unary(op, x) => ("unary", vec![(PLAIN, text(format!("{op:?}"))), ("operand", expr(x))]),
        ExprKind::Binary(op, a, b) => ("binary", vec![(PLAIN, text(op.source())), ("left", expr(a)), ("right", expr(b))]),
        ExprKind::Near { left, right, within } => {
            ("near", vec![("left", expr(left)), ("right", expr(right)), ("within", end(within))])
        }
        ExprKind::Call(f, args) => {
            ("call", vec![("fn", expr(f)), ("args", list(&args.positional, expr)), ("named", pairs(&args.named))])
        }
        ExprKind::Method(x, name, args) => ("method", vec![
            ("obj", expr(x)),
            (PLAIN, text(name)),
            ("args", list(&args.positional, expr)),
            ("named", pairs(&args.named)),
        ]),
        ExprKind::Attr(x, name) => ("attr", vec![("obj", expr(x)), (PLAIN, text(name))]),
        ExprKind::Index(x, i) => ("index", vec![("obj", expr(x)), ("index", expr(i))]),
        ExprKind::Maybe(x) => ("maybe", vec![(PLAIN, expr(x))]),
        ExprKind::Slice(x, a, b) => ("slice", vec![("obj", expr(x)), ("start", end(a)), ("stop", end(b))]),
        ExprKind::Pick(x, a, b) => ("pick", vec![("obj", expr(x)), ("x", axis(a)), ("y", axis(b))]),
        ExprKind::As { expr: x, ty, optional } => {
            ("as", vec![("expr", expr(x)), (PLAIN, text(optional.to_string())), ("type", type_expr(ty))])
        }
        ExprKind::If { cond, then, other } => {
            ("if", vec![("cond", expr(cond)), ("then", expr(then)), ("other", expr(other))])
        }
        ExprKind::Match(subject, arms) => {
            let arm = |a: &Arm| {
                let body = match &a.body {
                    ArmBody::Expr(e) => expr(e),
                    ArmBody::Block(b) => block(b),
                };
                node("arm", vec![("pattern", pattern(&a.pattern)), ("guard", maybe(a.guard.as_ref(), expr)), ("body", body)])
            };
            ("match", vec![("subject", expr(subject)), ("arms", list(arms, arm))])
        }
        ExprKind::Provide(layers, body) => ("provide", vec![("layers", list(layers, expr)), ("body", block(body))]),
    };
    Node { tag, id: Some(e.id), fields }
}
