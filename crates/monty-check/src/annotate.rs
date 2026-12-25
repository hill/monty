//! Types as written, turned into types as meant.

use crate::algebra::{self, function, merge_records, opaque, orderable, quantity, substitute, var, widen};
use crate::checker::{span_of, Binding, Checker, Scope};
use crate::effects::Span;
use crate::pred::{literal_misfit, Const};
use crate::signatures::table;
use crate::types::*;
use crate::OccKind;
use monty_syntax::ast::*;
use monty_syntax::lexer::KEYWORDS;
use monty_syntax::parser::BUILTIN_TYPES;
use std::rc::Rc;

/// The builtins a constraint may call, which is every pure one.
const PURE: &[&str] = &["len", "abs", "round", "floor", "min", "max", "num", "str", "range"];

const GENERIC: &[&str] = &["list", "Dist", "Stream", "Set", "Map", "Table", "Column"];

pub(crate) fn builtin_type(name: &str) -> Option<Ty> {
    Some(match name {
        "num" => algebra::num(),
        "str" => algebra::text(),
        "bool" => algebra::boolean(),
        "dur" => algebra::dur(),
        "nil" => algebra::nil(),
        "View" => Rc::new(Type::View),
        "Json" => algebra::json(),
        _ if BUILTIN_TYPES.contains(&name) => opaque(name),
        _ => return None,
    })
}

impl Checker {
    pub(crate) fn annotation(&mut self, t: &TypeExpr, at: Span) -> Ty {
        let one = |c: &mut Self, x: &TypeExpr, make: fn(Ty) -> Type| Rc::new(make(c.annotation(x, at)));
        match t {
            TypeExpr::Named(name, pos) => self.named_type(name, *pos, at),
            TypeExpr::App(name, args, pos) => self.applied_type(name, args, *pos, at),
            TypeExpr::Quantity(factors) => self.unit(factors, at),
            TypeExpr::List(x) => one(self, x, Type::List),
            TypeExpr::Opt(x) => one(self, x, Type::Opt),
            TypeExpr::Tuple(parts) => Rc::new(Type::Tuple(parts.iter().map(|p| self.annotation(p, at)).collect())),
            TypeExpr::Fn(params, ret) => {
                let params = params.iter().map(|p| self.annotation(p, at)).collect();
                function(params, self.annotation(ret, at))
            }
            TypeExpr::Lit(l) => Rc::new(Type::Lit(l.clone())),
            TypeExpr::Union(ls) => Rc::new(Type::Union(ls.clone())),
            TypeExpr::Refined(base, pred) => {
                let base = self.annotation(base, at);
                self.check_pred(pred, &base, &[], at);
                self.refined(base, pred)
            }
            TypeExpr::And(a, b) => {
                let (a, b) = (self.annotation(a, at), self.annotation(b, at));
                if [&a, &b].iter().any(|t| matches!(*algebra::open(t), Type::Var(_))) {
                    return var();
                }
                merge_records(&a, &b, &|t| self.pretty(t)).unwrap_or_else(|message| self.error(at, message))
            }
            TypeExpr::Record(fields) => self.record_type(fields, at),
        }
    }

    /// A name in the brackets is a type parameter if one is in scope, and a unit
    /// otherwise. Units need no declaring.
    fn unit(&mut self, factors: &[(String, i32)], at: Span) -> Ty {
        let mut out = Vec::new();
        for (name, power) in factors {
            if self.types.get(name).is_some() {
                return self.error(at, format!("{name} is a type, and num[...] wants a unit"));
            }
            let open = self.w.tyvars.iter().rev().find_map(|s| s.types.get(name.as_str()));
            out.push((open.map_or_else(|| Unit::Name(name.as_str().into()), |t| Unit::Open(t.clone())), *power));
        }
        quantity(out)
    }

    fn refined(&mut self, base: Ty, pred: &Expr) -> Ty {
        let pred = self.preds.entry(pred.id).or_insert_with(|| Rc::new(pred.clone())).clone();
        Rc::new(Type::Refined(Rc::new(Refinement { base, pred })))
    }

    fn record_type(&mut self, fields: &[TypeField], at: Span) -> Ty {
        let split = |t: &TypeExpr| match t {
            TypeExpr::Refined(base, pred) => (base.as_ref().clone(), Some(pred.as_ref().clone())),
            t => (t.clone(), None),
        };
        let parts: Vec<_> = fields.iter().map(|f| split(&f.ty)).collect();
        let bases: Vec<Ty> = parts.iter().map(|(base, _)| self.annotation(base, at)).collect();
        // A predicate can name a sibling, so every base is resolved before any
        // predicate is looked at.
        let siblings: Vec<(&str, Ty)> = fields.iter().zip(&bases).map(|(f, b)| (f.name.as_str(), widen(b))).collect();
        let mut out = Vec::new();
        for ((f, base), (_, pred)) in fields.iter().zip(&bases).zip(&parts) {
            let ty = match pred {
                Some(p) => {
                    self.check_pred(p, base, &siblings, at);
                    self.refined(base.clone(), p)
                }
                None => base.clone(),
            };
            let misfit = f.default.as_ref().and_then(|d| literal_misfit(&Const::from(d), &ty));
            if let Some(reason) = misfit {
                self.error(at, format!("the default for '{}' does not fit: {reason}", f.name));
            }
            out.push(Field { name: f.name.as_str().into(), ty, default: f.default.clone() });
        }
        Rc::new(Type::Record(RecordType { fields: out }))
    }

    fn named_type(&mut self, name: &str, pos: Pos, at: Span) -> Ty {
        if let Some(t) = self.w.tyvars.iter().rev().find_map(|s| s.types.get(name)) {
            return t.clone();
        }
        // `Seq` may come from a package that declares its own.
        let found = self.types.get(name).cloned();
        if let Some(t) = builtin_type(name).filter(|_| found.is_none()) {
            return t;
        }
        if found.is_none() && self.is_lost(name) {
            return var();
        }
        let Some(def) = found else {
            return self.error_try(at, format!("unknown type '{name}'"), format!("type {name} = ..."));
        };
        if !def.tyvars.is_empty() {
            let n = def.tyvars.len();
            let args = vec!["num"; n].join(", ");
            let plural = if n == 1 { "" } else { "s" };
            return self.error_try(at, format!("{name} wants {n} type argument{plural}"), format!("{name}[{args}]"));
        }
        self.occurs(span_of(pos.line, pos.col, name), name, &def.ty, def.site, OccKind::Type);
        def.ty
    }

    fn applied_type(&mut self, name: &str, args: &[TypeExpr], pos: Pos, at: Span) -> Ty {
        if GENERIC.contains(&name) && self.types.get(name).is_none() {
            return self.container(name, args, at);
        }
        let Some(def) = self.types.get(name).cloned() else {
            if self.is_lost(name) {
                return var();
            }
            return self.error_try(at, format!("unknown type '{name}'"), format!("type {name}[T] = ..."));
        };
        if def.tyvars.is_empty() {
            return self.error(at, format!("{name} is not generic and takes no type arguments"));
        }
        if def.tyvars.len() != args.len() {
            return self.error(at, format!("{name} wants {} type arguments, got {}", def.tyvars.len(), args.len()));
        }
        let args: Vec<Ty> = args.iter().map(|a| self.annotation(a, at)).collect();
        let ty = substitute(&def.ty, &def.tyvars.iter().cloned().zip(args).collect());
        self.occurs(span_of(pos.line, pos.col, name), name, &ty, def.site, OccKind::Type);
        ty
    }

    fn container(&mut self, name: &str, args: &[TypeExpr], at: Span) -> Ty {
        let wanted = if name == "Map" { 2 } else { 1 };
        if args.len() != wanted {
            return self.error(at, format!("{name} wants {wanted} type arguments, got {}", args.len()));
        }
        let first = self.annotation(&args[0], at);
        Rc::new(match name {
            "list" => Type::List(first),
            "Dist" => Type::Dist(first),
            "Stream" => Type::Stream(first),
            "Column" => Type::Col(first),
            "Set" => {
                self.keyable(at, &first, "set element");
                Type::Set(first)
            }
            "Map" => {
                self.keyable(at, &first, "map key");
                Type::Map(first, self.annotation(&args[1], at))
            }
            _ => {
                if !matches!(*algebra::open(&first), Type::Record(_) | Type::Param(..) | Type::Var(_)) {
                    let shown = self.pretty(&first);
                    let message = format!("a table's rows must be records, got {shown}");
                    return self.error_try(at, message, format!("{shown}[] is a list of them"));
                }
                Type::Table(first)
            }
        })
    }

    /// Monty hashes exactly the types it can order, so one rule serves both.
    pub(crate) fn keyable(&mut self, at: Span, t: &Ty, what: &str) {
        let t = self.resolve(t);
        if !orderable(&t) {
            let shown = self.pretty(&t);
            self.error(at, format!("a {what} must have an order, and {shown} has none"));
        }
    }

    /// A constraint sees `it`, its sibling fields and the pure builtins.
    fn check_pred(&mut self, pred: &Expr, base: &Ty, siblings: &[(&str, Ty)], at: Span) {
        let bind = |t: &Ty| Binding::new(t.clone(), at);
        let mut scope: Scope = siblings.iter().map(|(n, t)| (Name::from(*n), bind(t))).collect();
        scope.insert("it".into(), bind(&widen(base)));
        let saved = std::mem::replace(&mut self.scopes, vec![scope]);
        let pure = std::mem::replace(&mut self.pure, true);
        let t = self.expr(pred);
        (self.scopes, self.pure) = (saved, pure);
        let t = self.resolve(&t);
        if !matches!(*t, Type::Bool | Type::Var(_)) {
            let shown = self.pretty(&t);
            self.error(at, format!("a where constraint must be a bool, got {shown}"));
        }
        self.pure_pred(pred);
    }

    fn pure_pred(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Method(..) => {
                self.error(e, "a where constraint cannot call methods; constraints are pure");
            }
            ExprKind::Call(f, args) => {
                let name = if let ExprKind::Name(n) = &f.kind { n.as_str() } else { "?" };
                if !PURE.contains(&name) {
                    self.error(e, format!("a where constraint cannot call '{name}'; constraints are pure"));
                }
                args.positional.iter().chain(args.named.iter().map(|(_, v)| v)).for_each(|a| self.pure_pred(a));
            }
            ExprKind::Unary(_, x) | ExprKind::Attr(x, _) | ExprKind::Maybe(x) => self.pure_pred(x),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.pure_pred(a);
                self.pure_pred(b);
            }
            ExprKind::Near { left, right, within } => {
                [Some(left), Some(right), within.as_ref()].into_iter().flatten().for_each(|x| self.pure_pred(x));
            }
            ExprKind::Slice(x, a, b) => {
                [Some(x), a.as_ref(), b.as_ref()].into_iter().flatten().for_each(|x| self.pure_pred(x));
            }
            ExprKind::If { cond, then, other } => [cond, then, other].into_iter().for_each(|x| self.pure_pred(x)),
            ExprKind::List(xs) | ExprKind::Tuple(xs) => xs.iter().for_each(|x| self.pure_pred(x)),
            ExprKind::FString(parts) => parts.iter().for_each(|p| {
                if let FPart::Expr(x) = p {
                    self.pure_pred(x);
                }
            }),
            ExprKind::Num(_) | ExprKind::Dur(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Missing
            | ExprKind::Name(_) => {}
            _ => {
                self.error(e, "a where constraint is one comparison, and cannot hold this");
            }
        }
    }

    // ── doc comments ───────────────────────────────────────────────────

    /// Resolves every `[name]` a doc comment refers to.
    pub(crate) fn check_doc(&mut self, s: &Stmt, doc: &str) {
        for name in doc_references(doc) {
            let head = name.split('.').next().unwrap_or(&name);
            if self.lookup(head).is_some() || self.types.get(head).is_some() || builtin_word(head) {
                continue;
            }
            let params: Vec<String> = match &s.kind {
                StmtKind::Fn(f) => param_names(&f.sig.params),
                StmtKind::NativeFn(sig) => param_names(&sig.params),
                StmtKind::Layer(l) => param_names(&l.params),
                StmtKind::Type { ty: TypeExpr::Record(fields), .. } => fields.iter().map(|f| f.name.clone()).collect(),
                StmtKind::Service(s) => s.ops.iter().map(|o| o.name.clone()).collect(),
                _ => vec![],
            };
            if params.iter().any(|p| p == head) {
                continue;
            }
            let mut known: Vec<String> = params;
            known.extend(self.scopes.iter().flat_map(|s| s.keys()).map(|n| n.to_string()));
            known.extend(self.types.defs.iter().map(|d| d.name.to_string()));
            known.extend(crate::builtins::NAMES.iter().chain(BUILTIN_TYPES).chain(KEYWORDS).map(|n| n.to_string()));
            known.extend(table().all().iter().map(|s| s.name.to_string()));
            let hint = match closest(head, &known) {
                Some(near) => format!("[{near}]"),
                None => "name something in scope".into(),
            };
            self.error_try(s.pos, format!("doc reference [{name}] is unknown"), hint);
        }
    }
}

fn param_names(params: &[Param]) -> Vec<String> {
    params
        .iter()
        .flat_map(|p| match &p.pattern {
            Some(pattern) => pattern.names().into_iter().map(String::from).collect(),
            None => vec![p.name.clone()],
        })
        .collect()
}

fn builtin_word(word: &str) -> bool {
    const EXTRA: &[&str] =
        &["where", "to", "near", "within", "@", "~", "??", "&", "|>", "service", "layer", "provide", "needs"];
    crate::builtins::NAMES.contains(&word)
        || BUILTIN_TYPES.contains(&word)
        || GENERIC.contains(&word)
        || KEYWORDS.contains(&word)
        || EXTRA.contains(&word)
        || table().all().iter().any(|s| s.name == word)
}

/// The names in square brackets, except a markdown link's text and brackets
/// straight after a word, as in `num[deg]` or `xs[i]`, which are code.
fn doc_references(doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in doc.match_indices('[') {
        let Some((inside, after)) = doc[i + 1..].split_once(']') else { continue };
        if doc[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
        let named = inside.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && inside.chars().all(word);
        if (named || matches!(inside, "@" | "~" | "??" | "&" | "|>")) && !after.starts_with('(') {
            out.push(inside.to_string());
        }
    }
    out
}

/// The likeliest name for a misspelt one, when any is close enough.
fn closest(word: &str, known: &[String]) -> Option<String> {
    let score = |name: &String| {
        let (a, b): (Vec<char>, Vec<char>) = (word.chars().collect(), name.chars().collect());
        2.0 * matching(&a, &b) as f64 / (a.len() + b.len()).max(1) as f64
    };
    let best = known.iter().map(|n| (score(n), n)).filter(|(s, _)| *s >= 0.6);
    best.max_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.cmp(y.1))).map(|(_, n)| n.clone())
}

/// Characters two words share, in order, counted around their longest common
/// run.
fn matching(a: &[char], b: &[char]) -> usize {
    let (mut best, mut at) = (0, (0, 0));
    for i in 0..a.len() {
        for j in 0..b.len() {
            let run = a[i..].iter().zip(&b[j..]).take_while(|(x, y)| x == y).count();
            if run > best {
                (best, at) = (run, (i, j));
            }
        }
    }
    if best == 0 {
        return 0;
    }
    best + matching(&a[..at.0], &b[..at.1]) + matching(&a[at.0 + best..], &b[at.1 + best..])
}
