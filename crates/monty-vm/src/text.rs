//! Numbers as text, and JSON as text.

use crate::value::Json;

/// `%g` with a chosen number of significant digits.
pub fn general(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return special(v);
    }
    let digits = digits.max(1);
    if v == 0.0 {
        return "0".into();
    }
    let sci = format!("{:.*e}", digits - 1, v);
    let (mantissa, exp) = split_exp(&sci);
    if exp < -4 || exp >= digits as i32 {
        return format!("{}{}", trim_zeros(mantissa), exp_suffix(exp));
    }
    trim_zeros(&format!("{:.*}", (digits as i32 - 1 - exp) as usize, v)).to_string()
}

fn special(v: f64) -> String {
    match (v.is_nan(), v > 0.0) {
        (true, _) => "nan",
        (_, true) => "inf",
        _ => "-inf",
    }
    .into()
}

fn split_exp(sci: &str) -> (&str, i32) {
    let (m, e) = sci.split_once('e').unwrap_or((sci, "0"));
    (m, e.parse().unwrap_or(0))
}

fn exp_suffix(exp: i32) -> String {
    format!("e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s }
}

/// The shortest text that reads back as the same number, with a point or an
/// exponent so it always reads as a fraction.
pub fn shortest(v: f64) -> String {
    if !v.is_finite() {
        return special(v);
    }
    let sci = format!("{v:e}");
    let (mantissa, exp) = split_exp(&sci);
    if v != 0.0 && !(-4..16).contains(&exp) {
        return format!("{mantissa}{}", exp_suffix(exp));
    }
    let plain = format!("{v}");
    if plain.contains('.') { plain } else { plain + ".0" }
}

/// A number someone typed comes back as typed. One that arithmetic filled
/// with noise keeps six significant digits and never fewer than two decimals.
/// Twelve digits is the line between them, because float noise always runs to
/// sixteen.
pub fn number(v: f64) -> String {
    if let Some(n) = whole(v) {
        return n.to_string();
    }
    if !v.is_finite() {
        return special(v);
    }
    // Past this a number's own digits run out long before its zeros do.
    if v.abs() >= 1e21 {
        let text = shortest(v);
        return if text.len() <= 18 { text } else { general(v, 6) };
    }
    if v.fract() == 0.0 {
        return format!("{v:.0}");
    }
    let text = shortest(v);
    let digits = text.split('e').next().unwrap_or("");
    let count = digits.chars().filter(char::is_ascii_digit).skip_while(|c| *c == '0').count();
    if count <= 12 {
        return text;
    }
    if v.abs() < 1.0 {
        return general(v, 6);
    }
    let whole = format!("{:.0}", v.abs().trunc()).len();
    let decimals = 6usize.saturating_sub(whole).max(2);
    format!("{v:.decimals$}").trim_end_matches('0').to_string()
}

/// A number that an integer can stand for exactly, which prints several times
/// faster than a float does.
pub fn whole(v: f64) -> Option<i64> {
    (v.abs() < 9e15 && v.fract() == 0.0).then_some(v as i64)
}

pub fn duration(s: f64) -> String {
    if s >= 60.0 {
        return format!("{:.0}m{}s", (s / 60.0).floor(), general(s % 60.0, 6));
    }
    format!("{}s", general(s, 6))
}

pub fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("{s:?}"))
}

/// A string as monty source. `${` would read back as an interpolation.
pub fn string_source(s: &str) -> String {
    quoted(s).replace("${", "\\${")
}

fn json_number(n: &serde_json::Number, whole: bool) -> String {
    match n.as_f64() {
        Some(v) if n.is_f64() => {
            if whole && v.fract() == 0.0 { format!("{v:.0}") } else { shortest(v) }
        }
        _ => n.to_string(),
    }
}

/// JSON on one line. A whole number leaves without a point.
pub fn json_line(v: &Json) -> String {
    let mut out = String::new();
    write_json(v, None, 0, &mut out);
    out
}

/// JSON two spaces deep, for a person to read.
pub fn json_block(v: &Json) -> String {
    let mut out = String::new();
    write_json(v, Some(2), 0, &mut out);
    out
}

fn write_json(v: &Json, indent: Option<usize>, depth: usize, out: &mut String) {
    let gap = |out: &mut String, depth: usize| {
        if let Some(n) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(n * depth));
        }
    };
    let comma = if indent.is_some() { "," } else { ", " };
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Number(n) => out.push_str(&json_number(n, indent.is_none())),
        Json::String(s) => out.push_str(&quoted(s)),
        Json::Array(items) if items.is_empty() => out.push_str("[]"),
        Json::Object(items) if items.is_empty() => out.push_str("{}"),
        Json::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(comma);
                }
                gap(out, depth + 1);
                write_json(item, indent, depth + 1, out);
            }
            gap(out, depth);
            out.push(']');
        }
        Json::Object(items) => {
            out.push('{');
            for (i, (name, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(comma);
                }
                gap(out, depth + 1);
                out.push_str(&quoted(name));
                out.push_str(": ");
                write_json(item, indent, depth + 1, out);
            }
            gap(out, depth);
            out.push('}');
        }
    }
}

/// A sum that carries the rounding error of each addition, so ten tenths make
/// one.
pub fn sum(items: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut lost) = (0.0f64, 0.0f64);
    for x in items {
        let t = total + x;
        lost += if total.abs() >= x.abs() { (total - t) + x } else { (x - t) + total };
        total = t;
    }
    if lost.is_finite() { total + lost } else { total }
}

/// Written with exactly this many decimals, and no minus sign on a zero.
pub fn fixed(v: f64, places: usize) -> String {
    if !v.is_finite() {
        return special(v);
    }
    let out = format!("{v:.places$}");
    match out.strip_prefix('-') {
        Some(zero) if zero.chars().all(|c| matches!(c, '0' | '.')) => zero.into(),
        _ => out,
    }
}

/// Rounded to a number of decimal places, ties to even.
pub fn round(v: f64, places: i32) -> f64 {
    if !v.is_finite() || places > 300 {
        return v;
    }
    if places >= 0 {
        return format!("{:.*}", places as usize, v).parse().unwrap_or(v);
    }
    let scale = 10f64.powi(-places);
    if scale.is_finite() { (v / scale).round_ties_even() * scale } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_back_as_typed() {
        for (v, text) in [
            (3.5, "3.5"),
            (1.0 / 3.0, "0.333333"),
            (0.1 + 0.2, "0.3"),
            (2_911.251_234_567_89, "2911.25"),
            (1234567.8900000001, "1234567.89"),
            (1e22, "1e+22"),
            (1e-7, "1e-07"),
            (-0.0, "0"),
            (170.12099999999998, "170.121"),
        ] {
            assert_eq!(number(v), text);
        }
        assert_eq!(general(1234567.0, 6), "1.23457e+06");
        assert_eq!(general(0.0001, 6), "0.0001");
        assert_eq!(general(9.9999, 3), "10");
        assert_eq!(shortest(1e16), "1e+16");
        assert_eq!(duration(90.0), "1m30s");
        assert_eq!(sum([0.1; 10]), 1.0);
        assert_eq!(round(0.125, 2), 0.12);
        assert_eq!(round(2.675, 2), 2.67);
        assert_eq!(round(1250.0, -2), 1200.0);
    }
}
