//! A type as Json, for a program that reads one.

use monty_check::algebra::short;
use monty_check::pred::label;
use monty_check::types::Unit;
use monty_check::{Ty, Type};
use monty_syntax::ast::Lit;
use serde_json::{json, Value};

/// `pretty` says a type as its author would.
pub fn data(ty: &Ty, pretty: &dyn Fn(&Ty) -> String) -> Value {
    let display = pretty(ty);
    let of = |t: &Ty| data(t, pretty);
    let mut out = match &**ty {
        Type::Num | Type::Str | Type::Bool | Type::Dur | Type::Nil | Type::Missing | Type::View | Type::Json => {
            json!({"kind": "primitive", "name": display})
        }
        Type::Quantity(_) => json!({"kind": "quantity", "unit": display.trim_start_matches("num[").trim_end_matches(']')}),
        Type::Opaque(name) => json!({"kind": "opaque", "name": short(name)}),
        Type::List(t) => json!({"kind": "list", "element": of(t)}),
        Type::Stream(t) => json!({"kind": "stream", "element": of(t)}),
        Type::Set(t) => json!({"kind": "set", "element": of(t)}),
        Type::Table(t) => json!({"kind": "table", "row": of(t)}),
        Type::Col(t) => json!({"kind": "column", "element": of(t)}),
        Type::Map(k, v) => json!({"kind": "map", "key": of(k), "value": of(v)}),
        Type::Tuple(parts) => json!({"kind": "tuple", "parts": parts.iter().map(of).collect::<Vec<_>>()}),
        Type::Dist(t) => json!({"kind": "distribution", "payload": of(t)}),
        Type::Opt(t) => json!({"kind": "optional", "inner": of(t)}),
        Type::Record(r) => {
            let field = |f: &monty_check::types::Field| {
                let mut out = json!({"name": f.name.as_ref(), "type": of(&f.ty)});
                if let Some(default) = &f.default {
                    out["default"] = literal(default);
                }
                out
            };
            let mut out = json!({"kind": "record", "fields": r.fields.iter().map(field).collect::<Vec<_>>()});
            if !display.starts_with('{') {
                out["name"] = display.as_str().into();
            }
            out
        }
        Type::Fn(f) => {
            let parameter = |(i, t): (usize, &Ty)| {
                json!({"name": f.meta.names.get(i).map(|n| n.as_ref()), "required": i < f.required(), "type": of(t)})
            };
            let mut out = json!({
                "kind": "function",
                "parameters": f.params.iter().enumerate().map(parameter).collect::<Vec<_>>(),
                "returns": of(&f.ret),
            });
            if !f.needs.is_empty() {
                out["needs"] = f.needs.iter().map(|n| short(n)).collect::<Vec<_>>().into();
            }
            out
        }
        Type::Lit(l) => json!({"kind": "literal", "value": literal(l)}),
        Type::Union(ls) => {
            let one = |l: &Lit| {
                let t = std::rc::Rc::new(Type::Lit(l.clone()));
                of(&t)
            };
            json!({"kind": "union", "members": ls.iter().map(one).collect::<Vec<_>>()})
        }
        Type::Refined(r) => json!({"kind": "refinement", "base": of(&r.base), "where": label(r, None)}),
        // Its fields lead back to it, so the name has to do.
        Type::Rec(_, args) => json!({"kind": "recursive", "name": display, "arguments": args.iter().map(of).collect::<Vec<_>>()}),
        Type::Param(..) | Type::Var(_) => json!({"kind": "variable"}),
        Type::Module(_) => json!({"kind": "module", "name": display}),
        Type::Service(s) => {
            let op = |(name, t): &(monty_check::Name, Ty)| json!({"name": name.as_ref(), "type": of(t)});
            json!({"kind": "service", "name": short(&s.name), "operations": s.ops.iter().map(op).collect::<Vec<_>>()})
        }
        Type::Layer(s) => json!({"kind": "layer", "service": short(&s.name)}),
    };
    out["display"] = display.into();
    out
}

fn literal(l: &Lit) -> Value {
    match l {
        Lit::Num(n) | Lit::Dur(n) => json!(n),
        Lit::Str(s) => json!(s),
        Lit::Bool(b) => json!(b),
    }
}

/// Whether nothing pinned a type down, so that anything would seem to fit.
pub fn unknown(ty: &Ty) -> bool {
    match &**ty {
        Type::Var(_) => true,
        Type::Quantity(units) => units.iter().any(|(u, _)| matches!(u, Unit::Open(t) if unknown(t))),
        _ => false,
    }
}
