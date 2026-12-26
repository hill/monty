//! A type as the JSON schema a model fills in. Enums, bounds, defaults and
//! required fields travel, and any other constraint is judged when the answer
//! comes back.

use crate::value::Json;
use monty_check::algebra::open;
use monty_check::types::RecordType;
use monty_check::{Ty, Type};
use monty_syntax::ast::{BinOp, Expr, ExprKind, Lit};
use serde_json::{json, Map};

fn number(n: f64) -> Json {
    // A server that wants an integer refuses 1.0.
    if n.fract() == 0.0 && n.abs() < 9e15 { json!(n as i64) } else { json!(n) }
}

fn literal(l: &Lit) -> Json {
    match l {
        Lit::Num(n) | Lit::Dur(n) => number(*n),
        Lit::Str(s) => json!(s),
        Lit::Bool(b) => json!(b),
    }
}

/// How often a type that holds itself is written out before the schema stops
/// saying what is inside.
const TURNS: usize = 3;

pub fn schema(t: &Ty) -> Json {
    of(t, 0).unwrap_or_else(|| json!({}))
}

/// None for a type inside itself once too often.
fn of(t: &Ty, turns: usize) -> Option<Json> {
    let turns = turns + usize::from(matches!(&**t, Type::Rec(..)));
    if turns > TURNS {
        return None;
    }
    Some(match &*open(t) {
        Type::Num | Type::Quantity(_) => json!({"type": "number"}),
        Type::Dur => json!({"type": "number", "description": "seconds"}),
        Type::Str => json!({"type": "string"}),
        Type::Bool => json!({"type": "boolean"}),
        Type::Lit(l) => json!({"const": literal(l)}),
        Type::Union(ls) => json!({"enum": ls.iter().map(literal).collect::<Vec<_>>()}),
        Type::List(x) | Type::Table(x) => match of(x, turns) {
            Some(items) => json!({"type": "array", "items": items}),
            None => json!({"type": "array"}),
        },
        Type::Map(_, v) => json!({"type": "object", "additionalProperties": of(v, turns).unwrap_or_else(|| json!({}))}),
        Type::Opt(x) => return of(x, turns),
        Type::Refined(r) => {
            let mut out = of(&r.base, turns)?;
            bound(&r.pred, &mut out);
            out
        }
        Type::Record(r) => record(r, turns),
        _ => json!({}),
    })
}

fn record(r: &RecordType, turns: usize) -> Json {
    let (mut fields, mut required) = (Map::new(), vec![]);
    for f in &r.fields {
        let needed = f.default.is_none() && !matches!(&*open(&f.ty), Type::Opt(_));
        let mut one = match of(&f.ty, turns) {
            Some(one) => one,
            None if needed => json!({}),
            None => continue,
        };
        if let Some(d) = &f.default {
            one["default"] = literal(d);
        }
        if needed {
            required.push(f.name.to_string());
        }
        fields.insert(f.name.to_string(), one);
    }
    json!({"type": "object", "properties": fields, "required": required})
}

/// Adds what a constraint says about `it`, where a schema has a word for it.
fn bound(pred: &Expr, out: &mut Json) {
    let ExprKind::Binary(op, left, right) = &pred.kind else { return };
    if *op == BinOp::And {
        bound(left, out);
        bound(right, out);
        return;
    }
    let (ExprKind::Name(name), ExprKind::Num(n)) = (&left.kind, &right.kind) else { return };
    let word = match op {
        BinOp::Ge => "minimum",
        BinOp::Gt => "exclusiveMinimum",
        BinOp::Le => "maximum",
        BinOp::Lt => "exclusiveMaximum",
        _ => return,
    };
    if name == "it" {
        out[word] = number(*n);
    }
}
