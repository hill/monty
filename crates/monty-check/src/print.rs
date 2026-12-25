//! Expressions, patterns and literals as source, for messages.

use monty_syntax::ast::*;

/// A number as someone would type it. Float noise runs to sixteen digits, so
/// anything past twelve came from arithmetic and is cut to six.
pub fn number(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.into();
    }
    if v.fract() == 0.0 {
        return format!("{}", if v == 0.0 { 0.0 } else { v });
    }
    let shown = shortest(v);
    let mantissa = shown.split('e').next().unwrap_or(&shown);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if digits.trim_start_matches('0').len() <= 12 {
        return shown;
    }
    if v.abs() < 1.0 {
        return significant(v, 6);
    }
    let whole = (v.abs().trunc()).to_string().len();
    let places = 6usize.saturating_sub(whole).max(2);
    format!("{v:.places$}").trim_end_matches('0').to_string()
}

/// The fewest digits that read back as the same number. Small and large ones
/// take an exponent.
pub fn shortest(v: f64) -> String {
    let size = v.abs();
    if size == 0.0 || (1e-4..1e16).contains(&size) {
        return format!("{v}");
    }
    exponent(&format!("{v:e}"))
}

/// `1.5e-7` with at least two digits in the exponent and a sign on it.
fn exponent(text: &str) -> String {
    let Some((mantissa, power)) = text.split_once('e') else { return text.into() };
    let (sign, digits) = match power.strip_prefix('-') {
        Some(d) => ('-', d),
        None => ('+', power),
    };
    format!("{mantissa}e{sign}{digits:0>2}")
}

fn significant(v: f64, digits: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let science = format!("{v:.*e}", digits - 1);
    let (mantissa, power) = science.split_once('e').unwrap_or((&science, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let trim = |s: &str| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.into() };
    if power < -4 || power >= digits as i32 {
        return exponent(&format!("{}e{power}", trim(mantissa)));
    }
    let places = (digits as i32 - 1 - power).max(0) as usize;
    trim(&format!("{v:.places$}"))
}

pub fn duration(seconds: f64) -> String {
    if seconds >= 60.0 {
        return format!("{}m{}s", (seconds / 60.0).floor(), significant(seconds % 60.0, 6));
    }
    format!("{}s", significant(seconds, 6))
}

/// A string as the lexer reads it back.
pub fn string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out.replace("${", "\\${")
}

pub fn literal(lit: &Lit) -> String {
    match lit {
        Lit::Num(n) => number(*n),
        Lit::Dur(n) => duration(*n),
        Lit::Bool(b) => b.to_string(),
        Lit::Str(s) => string(s),
    }
}

pub fn pattern(p: &Pattern) -> String {
    let all = |ps: &[Pattern]| ps.iter().map(pattern).collect::<Vec<_>>();
    match &p.kind {
        PatternKind::Wild => "_".into(),
        PatternKind::Bind(name) => name.clone(),
        PatternKind::Lit(lit) => literal(lit),
        PatternKind::Missing => "missing".into(),
        PatternKind::Or(options) => all(options).join(" or "),
        PatternKind::Record(fields, rest) => {
            let field = |(name, sub): &(String, Pattern)| match &sub.kind {
                PatternKind::Bind(n) if n == name => name.clone(),
                _ => format!("{name}: {}", pattern(sub)),
            };
            let mut parts: Vec<_> = fields.iter().map(field).collect();
            parts.extend(rest.iter().map(|r| format!("...{}", r.name)));
            format!("{{{}}}", parts.join(", "))
        }
        PatternKind::List(items, rest) => {
            let mut parts = all(items);
            parts.extend(rest.iter().map(|r| format!("...{}", r.name)));
            format!("[{}]", parts.join(", "))
        }
        PatternKind::Tuple(items) => format!("({})", all(items).join(", ")),
    }
}

const NOT: u8 = 5;
const NEAR: u8 = 6;
const RANGE: u8 = 11;
const UNARY: u8 = 15;
const POWER: u8 = 16;
const ATOM: u8 = 17;

/// How tightly an operator binds, loosest first.
fn tier(op: BinOp) -> u8 {
    use BinOp::*;
    match op {
        Bar => 1,
        Or => 2,
        And => 3,
        At => 4,
        Eq | Ne | Lt | Le | Gt | Ge | In => NEAR,
        BitXor => 7,
        BitAnd => 8,
        Coalesce => 9,
        Like => 10,
        To => RANGE,
        Shl | Shr => 12,
        Add | Sub => 13,
        Mul | Div | Rem => 14,
        Pow => POWER,
    }
}

pub fn expr(e: &Expr) -> String {
    graded(e, 0)
}

fn wrap(text: String, tight: bool) -> String {
    if tight { format!("({text})") } else { text }
}

/// `least` is the loosest tier that needs no brackets here.
fn graded(e: &Expr, least: u8) -> String {
    let args = |a: &Args| {
        let mut parts: Vec<_> = a.positional.iter().map(expr).collect();
        parts.extend(a.named.iter().map(|(n, v)| format!("{n}: {}", expr(v))));
        parts.join(", ")
    };
    let span = |a: &Option<Box<Expr>>| a.as_ref().map(|x| expr(x)).unwrap_or_default();
    match &e.kind {
        ExprKind::Num(n) => shortest(*n),
        ExprKind::Dur(n) => format!("{}s", shortest(*n)),
        ExprKind::Str(s) => string(s),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Missing => "missing".into(),
        ExprKind::Hole => "?".into(),
        ExprKind::Name(n) => n.clone(),
        ExprKind::List(items) => format!("[{}]", items.iter().map(expr).collect::<Vec<_>>().join(", ")),
        ExprKind::Tuple(items) => format!("({})", items.iter().map(expr).collect::<Vec<_>>().join(", ")),
        ExprKind::Record(items) => {
            let item = |i: &RecordItem| match i {
                RecordItem::Field(n, v) => format!("{n}: {}", expr(v)),
                RecordItem::Spread(v) => format!("...{}", expr(v)),
            };
            format!("{{{}}}", items.iter().map(item).collect::<Vec<_>>().join(", "))
        }
        ExprKind::Unary(op, x) => {
            let (sign, tier) = match op {
                UnOp::Neg => ("-", UNARY),
                UnOp::BitNot => ("~", UNARY),
                UnOp::Not => ("not ", NOT),
            };
            wrap(format!("{sign}{}", graded(x, tier)), tier < least)
        }
        ExprKind::Binary(op, a, b) => {
            let own = tier(*op);
            // A range has to read as one value beside a comparison.
            let ranged = |x: &Expr| op.is_comparison() && matches!(x.kind, ExprKind::Binary(BinOp::To, ..));
            let evidence = *op == BinOp::At && matches!(a.kind, ExprKind::Binary(..) | ExprKind::Near { .. });
            let left_tier = if matches!(op, BinOp::Coalesce | BinOp::To | BinOp::Pow) { own + 1 } else { own };
            let right_tier = match op {
                BinOp::Coalesce => own,
                BinOp::Pow => UNARY,
                _ => own + 1,
            };
            let left = if ranged(a) || evidence { format!("({})", expr(a)) } else { graded(a, left_tier) };
            wrap(format!("{left} {} {}", op.source(), graded(b, right_tier)), own < least)
        }
        ExprKind::Near { left, right, within } => {
            let mut text = format!("{} near {}", graded(left, NEAR), graded(right, NEAR + 1));
            if let Some(w) = within {
                text += &format!(" within {}", graded(w, NEAR + 1));
            }
            wrap(text, NEAR < least)
        }
        ExprKind::Call(f, a) => format!("{}({})", graded(f, ATOM), args(a)),
        ExprKind::Method(x, name, a) => format!("{}.{name}({})", graded(x, ATOM), args(a)),
        ExprKind::Maybe(x) => format!("{}?", graded(x, ATOM)),
        ExprKind::Attr(x, name) => format!("{}.{name}", graded(x, ATOM)),
        ExprKind::Index(x, i) => format!("{}[{}]", graded(x, ATOM), expr(i)),
        ExprKind::Slice(x, a, b) => format!("{}[{}:{}]", graded(x, ATOM), span(a), span(b)),
        ExprKind::If { cond, then, other } => {
            format!("if {} {{ {} }} else {{ {} }}", expr(cond), expr(then), expr(other))
        }
        ExprKind::FString(parts) => {
            let part = |p: &FPart| match p {
                FPart::Text(t) => {
                    let s = string(t);
                    s[1..s.len() - 1].to_string()
                }
                FPart::Expr(x) => format!("${{{}}}", expr(x)),
            };
            format!("\"{}\"", parts.iter().map(part).collect::<String>())
        }
        ExprKind::As { expr: x, optional, .. } => format!("{} as{} ...", graded(x, ATOM), if *optional { "?" } else { "" }),
        ExprKind::Fn(_) => "fn(...)".into(),
        ExprKind::Match(x, _) => format!("match {} {{ ... }}", expr(x)),
        ExprKind::Pick(x, ..) => format!("{}[...]", graded(x, ATOM)),
        ExprKind::Provide(..) => "provide ... { ... }".into(),
    }
}
