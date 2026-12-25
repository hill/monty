//! Running a `where` predicate. A constraint is pure and reads only `it` and
//! its sibling fields, so this small evaluator is the whole of what it needs.

use crate::algebra::{open, pretty, widen};
use crate::print;
use crate::types::{Name, Refinement, Ty, Type};
use monty_syntax::ast::{BinOp, Expr, ExprKind, FPart, Lit, UnOp};
use monty_syntax::Error;
use std::cmp::Ordering;
use std::rc::Rc;

/// A value a predicate can see.
#[derive(Debug, Clone, PartialEq)]
pub enum Const {
    Missing,
    Num(f64),
    /// Seconds.
    Dur(f64),
    Bool(bool),
    Str(Rc<str>),
    List(Rc<Vec<Const>>),
    Tuple(Rc<Vec<Const>>),
    Record(Rc<Vec<(Name, Const)>>),
}

impl From<&Lit> for Const {
    fn from(lit: &Lit) -> Self {
        match lit {
            Lit::Num(n) => Const::Num(*n),
            Lit::Dur(n) => Const::Dur(*n),
            Lit::Bool(b) => Const::Bool(*b),
            Lit::Str(s) => Const::Str(s.as_str().into()),
        }
    }
}

impl std::fmt::Display for Const {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let all = |xs: &[Const]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
        match self {
            Const::Missing => write!(f, "missing"),
            Const::Num(n) => write!(f, "{}", print::number(*n)),
            Const::Dur(n) => write!(f, "{}", print::duration(*n)),
            Const::Bool(b) => write!(f, "{b}"),
            Const::Str(s) => write!(f, "{}", print::string(s)),
            Const::List(xs) => write!(f, "[{}]", all(xs)),
            Const::Tuple(xs) => write!(f, "({})", all(xs)),
            Const::Record(xs) => {
                let shown: Vec<_> = xs.iter().map(|(n, x)| format!("{n}: {x}")).collect();
                write!(f, "{{{}}}", shown.join(", "))
            }
        }
    }
}

type Scope<'a> = &'a dyn Fn(&str) -> Option<Const>;

fn fail<T>(e: &Expr, message: impl Into<String>) -> Result<T, Error> {
    Err(Error::new(message, e.pos.line))
}

/// Evaluates a predicate. `scope` answers `it` and the sibling fields, and is
/// asked only for the names the predicate mentions, so a caller can convert
/// its values on demand.
pub fn eval(pred: &Expr, scope: Scope) -> Result<Const, Error> {
    let e = pred;
    let whole = |v: Const, what: &str| match v {
        Const::Num(n) if n.fract() == 0.0 => Ok(n as i64),
        v => fail(e, format!("{what} must be a whole number, got {v}")),
    };
    Ok(match &e.kind {
        ExprKind::Num(n) => Const::Num(*n),
        ExprKind::Dur(n) => Const::Dur(*n),
        ExprKind::Str(s) => Const::Str(s.as_str().into()),
        ExprKind::Bool(b) => Const::Bool(*b),
        ExprKind::Missing => Const::Missing,
        ExprKind::Name(n) => scope(n).ok_or_else(|| Error::new(format!("unknown name '{n}'"), e.pos.line))?,
        ExprKind::List(items) => Const::List(Rc::new(items.iter().map(|x| eval(x, scope)).collect::<Result<_, _>>()?)),
        ExprKind::Tuple(items) => Const::Tuple(Rc::new(items.iter().map(|x| eval(x, scope)).collect::<Result<_, _>>()?)),
        ExprKind::FString(parts) => {
            let mut out = String::new();
            for part in parts {
                match part {
                    FPart::Text(t) => out.push_str(t),
                    FPart::Expr(x) => out.push_str(&plain(&eval(x, scope)?)),
                }
            }
            Const::Str(out.into())
        }
        ExprKind::Unary(op, x) => match (op, eval(x, scope)?) {
            (UnOp::Neg, Const::Num(n)) => Const::Num(-n),
            (UnOp::Not, Const::Bool(b)) => Const::Bool(!b),
            (UnOp::BitNot, v) => Const::Num(!whole(v, "a bit pattern")? as f64),
            (_, v) => return fail(e, format!("cannot negate {v}")),
        },
        ExprKind::Binary(BinOp::And, a, b) => match eval(a, scope)? {
            Const::Bool(false) => Const::Bool(false),
            _ => eval(b, scope)?,
        },
        ExprKind::Binary(BinOp::Or, a, b) => match eval(a, scope)? {
            Const::Bool(true) => Const::Bool(true),
            _ => eval(b, scope)?,
        },
        ExprKind::Binary(BinOp::Coalesce, a, b) => match eval(a, scope)? {
            Const::Missing => eval(b, scope)?,
            v => v,
        },
        ExprKind::Binary(op, a, b) => binary(e, *op, eval(a, scope)?, eval(b, scope)?)?,
        ExprKind::Near { left, right, within } => {
            let within = within.as_ref().map(|w| eval(w, scope)).transpose()?;
            match (eval(left, scope)?, eval(right, scope)?) {
                (Const::Num(x), Const::Num(y)) | (Const::Dur(x), Const::Dur(y)) => {
                    // One part in a million, with a floor so that comparing
                    // with zero does not demand exactness.
                    let slack = match within {
                        Some(Const::Num(t) | Const::Dur(t)) => t,
                        _ => (1e-6 * x.abs().max(y.abs())).max(1e-12),
                    };
                    Const::Bool((x - y).abs() <= slack)
                }
                (a, b) => return fail(e, format!("near cannot compare {a} and {b}")),
            }
        }
        ExprKind::If { cond, then, other } => match eval(cond, scope)? {
            Const::Bool(true) => eval(then, scope)?,
            Const::Bool(false) => eval(other, scope)?,
            v => return fail(e, format!("condition must be a bool, got {v}")),
        },
        ExprKind::Attr(x, name) => match eval(x, scope)? {
            Const::Record(fields) => match fields.iter().find(|(n, _)| **n == **name) {
                Some((_, v)) => v.clone(),
                None => return fail(e, format!("record has no field '{name}'")),
            },
            v => return fail(e, format!("{v} has no field '{name}'")),
        },
        ExprKind::Index(x, i) => {
            let from = eval(x, scope)?;
            let at = whole(eval(i, scope)?, "an index")?;
            let items: Vec<Const> = match &from {
                Const::List(xs) | Const::Tuple(xs) => xs.to_vec(),
                Const::Str(s) => s.chars().map(|c| Const::Str(c.to_string().into())).collect(),
                v => return fail(e, format!("cannot index {v}")),
            };
            let n = items.len() as i64;
            let spot = if at < 0 { at + n } else { at };
            match usize::try_from(spot).ok().and_then(|s| items.get(s)) {
                Some(v) => v.clone(),
                None => return fail(e, format!("index {at} out of range for length {n}")),
            }
        }
        ExprKind::Slice(x, a, b) => {
            let from = eval(x, scope)?;
            let bound = |b: &Option<Box<Expr>>| b.as_ref().map(|b| whole(eval(b, scope)?, "a slice bound")).transpose();
            let (a, b) = (bound(a)?, bound(b)?);
            let cut = |n: usize| {
                let place = |at: i64| (if at < 0 { at + n as i64 } else { at }).clamp(0, n as i64) as usize;
                let (a, b) = (a.map_or(0, place), b.map_or(n, place));
                (a, b.max(a))
            };
            match &from {
                Const::List(xs) => {
                    let (a, b) = cut(xs.len());
                    Const::List(Rc::new(xs[a..b].to_vec()))
                }
                Const::Str(s) => {
                    let (a, b) = cut(s.chars().count());
                    Const::Str(s.chars().skip(a).take(b - a).collect::<String>().into())
                }
                v => return fail(e, format!("cannot slice {v}")),
            }
        }
        ExprKind::Call(f, args) => {
            let ExprKind::Name(name) = &f.kind else { return fail(e, "a constraint calls builtins only") };
            let args = args.positional.iter().map(|a| eval(a, scope)).collect::<Result<Vec<_>, _>>()?;
            call(e, name, &args)?
        }
        _ => return fail(e, "a constraint cannot run this"),
    })
}

/// A value as text, where a string is itself and not a quoted one.
fn plain(v: &Const) -> String {
    match v {
        Const::Str(s) => s.to_string(),
        v => v.to_string(),
    }
}

fn order(a: &Const, b: &Const) -> Option<Ordering> {
    match (a, b) {
        (Const::Num(x), Const::Num(y)) | (Const::Dur(x), Const::Dur(y)) => x.partial_cmp(y),
        (Const::Str(x), Const::Str(y)) => Some(x.cmp(y)),
        (Const::Tuple(x), Const::Tuple(y)) if x.len() == y.len() => {
            for (p, q) in x.iter().zip(&**y) {
                match order(p, q)? {
                    Ordering::Equal => {}
                    unequal => return Some(unequal),
                }
            }
            Some(Ordering::Equal)
        }
        _ => None,
    }
}

fn binary(e: &Expr, op: BinOp, a: Const, b: Const) -> Result<Const, Error> {
    use BinOp::*;
    use Const::*;
    let divided = |x: f64, y: f64| if y == 0.0 { fail(e, "division by zero") } else { Ok(x / y) };
    Ok(match (op, &a, &b) {
        (Eq, ..) => Bool(a == b),
        (Ne, ..) => Bool(a != b),
        (Lt | Le | Gt | Ge, ..) => match order(&a, &b) {
            Some(o) => Bool(match op {
                Lt => o.is_lt(),
                Le => o.is_le(),
                Gt => o.is_gt(),
                _ => o.is_ge(),
            }),
            // Nothing is above or below a nan.
            None if matches!((&a, &b), (Num(_), Num(_)) | (Dur(_), Dur(_))) => Bool(false),
            None => return fail(e, format!("cannot compare {a} and {b}")),
        },
        (In, x, List(xs)) => Bool(xs.contains(x)),
        (In, Str(x), Str(s)) => Bool(s.contains(&**x)),
        (In, Str(x), Record(fields)) => Bool(fields.iter().any(|(n, _)| **n == **x)),
        (Add, Num(x), Num(y)) => Num(x + y),
        (Sub, Num(x), Num(y)) => Num(x - y),
        (Mul, Num(x), Num(y)) => Num(x * y),
        (Div, Num(x), Num(y)) => Num(divided(*x, *y)?),
        (Pow, Num(x), Num(y)) => match x.powf(*y) {
            n if n.is_nan() || (*x == 0.0 && *y < 0.0) => return fail(e, format!("{x} ** {y} has no real answer")),
            n => Num(n),
        },
        // The sign follows the divisor.
        (Rem, Num(x), Num(y)) => {
            divided(*x, *y)?;
            let r = x % y;
            Num(if r != 0.0 && (r < 0.0) != (*y < 0.0) { r + y } else { r })
        }
        (Add, Dur(x), Dur(y)) => Dur(x + y),
        (Sub, Dur(x), Dur(y)) => Dur(x - y),
        (Mul, Dur(x), Num(y)) | (Mul, Num(x), Dur(y)) => Dur(x * y),
        (Div, Dur(x), Num(y)) => Dur(divided(*x, *y)?),
        (Div, Dur(x), Dur(y)) => Num(divided(*x, *y)?),
        (Add, Str(x), Str(y)) => Str(format!("{x}{y}").into()),
        (Add, List(x), List(y)) => List(Rc::new(x.iter().chain(&**y).cloned().collect())),
        (Bar | BitAnd | BitXor | Shl | Shr, Num(x), Num(y)) if x.fract() == 0.0 && y.fract() == 0.0 => {
            let (x, y) = (*x as i64, *y as i64);
            let shift = u32::try_from(y).ok().filter(|s| *s < 64);
            Num(match (op, shift) {
                (Bar, _) => x | y,
                (BitAnd, _) => x & y,
                (BitXor, _) => x ^ y,
                (Shl, Some(s)) => x.wrapping_shl(s),
                (Shr, Some(s)) => x >> s,
                _ => return fail(e, format!("cannot shift by {y}")),
            } as f64)
        }
        _ => return fail(e, format!("cannot {} {a} and {b}", op.source())),
    })
}

fn call(e: &Expr, name: &str, args: &[Const]) -> Result<Const, Error> {
    use Const::*;
    Ok(match (name, args) {
        ("len", [Str(s)]) => Num(s.chars().count() as f64),
        ("len", [List(xs)]) => Num(xs.len() as f64),
        ("len", [Record(xs)]) => Num(xs.len() as f64),
        ("abs", [Num(n)]) => Num(n.abs()),
        ("floor", [Num(n)]) => Num(n.floor()),
        ("round", [Num(n)]) => Num(n.round_ties_even()),
        ("round", [Num(n), Num(p)]) if p.fract() == 0.0 && *p >= 0.0 => {
            Num(format!("{n:.*}", *p as usize).parse().unwrap_or(*n))
        }
        ("round", [Num(n), Num(p)]) if p.fract() == 0.0 => {
            let unit = 10f64.powi(-*p as i32);
            Num((n / unit).round_ties_even() * unit)
        }
        ("min" | "max", [Num(first), rest @ ..]) if !rest.is_empty() => {
            let mut best = *first;
            for r in rest {
                let Num(n) = r else { return fail(e, format!("{name} wants numbers, got {r}")) };
                best = if name == "min" { best.min(*n) } else { best.max(*n) };
            }
            Num(best)
        }
        ("num", [Num(n)]) => Num(*n),
        ("num", [Str(s)]) => match s.trim().parse() {
            Ok(n) => Num(n),
            Err(_) => return fail(e, format!("cannot read {} as a number", args[0])),
        },
        ("str", [v]) => Str(plain(v).into()),
        ("range", args) if (1..=3).contains(&args.len()) => {
            let nums = args.iter().map(|a| if let Num(n) = a { Some(*n) } else { None }).collect::<Option<Vec<_>>>();
            let (start, stop, step) = match nums.as_deref() {
                Some([b]) => (0.0, *b, 1.0),
                Some([a, b]) => (*a, *b, 1.0),
                Some([a, b, s]) if *s != 0.0 => (*a, *b, *s),
                _ => return fail(e, "range wants one to three numbers"),
            };
            let count = ((stop - start) / step).ceil().max(0.0) as usize;
            List(Rc::new((0..count).map(|i| Num(start + step * i as f64)).collect()))
        }
        _ => return fail(e, format!("a constraint cannot call '{name}' like this")),
    })
}

/// A constraint as its author would say it. With a field's name, `it >= 0`
/// reads `total >= 0`.
pub fn label(refinement: &Refinement, field: Option<&str>) -> String {
    let text = print::expr(&refinement.pred);
    let Some(field) = field else { return text };
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("it") {
        let before = rest[..at].chars().next_back().or_else(|| out.chars().next_back());
        out.push_str(&rest[..at]);
        rest = &rest[at + 2..];
        out.push_str(if word(before) || word(rest.chars().next()) { "it" } else { field });
    }
    out + rest
}

/// Why a literal does not fit a type, or None when it does. A constraint that
/// needs a sibling to judge it passes here and is judged at run time.
pub fn literal_misfit(value: &Const, ty: &Ty) -> Option<String> {
    let named = |t: &Ty| pretty(t, &|_| None);
    match &*open(ty) {
        Type::Opt(_) if *value == Const::Missing => None,
        Type::Opt(inner) => literal_misfit(value, inner),
        Type::Refined(r) => literal_misfit(value, &r.base).or_else(|| {
            let scope = |n: &str| (n == "it").then(|| value.clone());
            match eval(&r.pred, &scope) {
                Ok(Const::Bool(true)) | Err(_) => None,
                Ok(_) => Some(format!("{value} fails {}", label(r, None))),
            }
        }),
        Type::Lit(l) => (Const::from(l) != *value).then(|| format!("{value} is not {}", print::literal(l))),
        Type::Union(ls) => {
            let listed = ls.iter().any(|l| Const::from(l) == *value);
            (!listed).then(|| format!("{value} is not {}", named(ty)))
        }
        _ => {
            let fits = matches!(
                (value, &*widen(ty)),
                (Const::Num(_), Type::Num | Type::Quantity(_) | Type::Dur)
                    | (Const::Dur(_), Type::Dur)
                    | (Const::Bool(_), Type::Bool)
                    | (Const::Str(_), Type::Str)
                    | (_, Type::Var(_) | Type::Param(..) | Type::Json)
            );
            (!fits).then(|| format!("wanted {}, got {value}", named(ty)))
        }
    }
}
