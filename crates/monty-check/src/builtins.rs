//! Typing a call to a builtin.

use crate::algebra::{boolean, dist, dur, function, json, list, nil, num, numeric, opaque, open, opt, stream, text, var, widen};
use crate::checker::Checker;
use crate::types::*;
use monty_syntax::ast::*;
use std::rc::Rc;

/// Every builtin function, in no particular order.
pub const NAMES: &[&str] = &[
    "print", "Map", "Set", "Table", "Column", "len", "fields", "fail", "json_of", "json_object", "cell", "cell_ptr",
    "cell_str", "ptr_of", "null", "is_null", "range", "files", "read", "connect", "serve", "stdin", "tail", "watch",
    "json", "json_text", "image", "rgb", "colour", "paint", "audio", "video", "gauss", "uniform", "bernoulli",
    "choice", "sample", "mean", "sd", "p", "prob", "given", "observe", "ess", "hist", "boxplot", "density", "slider",
    "seed", "beside", "min", "max", "abs", "round", "floor", "str", "num", "ord", "chr",
];

/// The parameters and return of a builtin that needs nothing said beyond them.
fn simple(name: &str) -> Option<(Vec<Ty>, Ty)> {
    let colour = || opaque("Colour");
    Some(match name {
        "json_object" => (vec![list(text()), list(json())], json()),
        "cell" => (vec![], opaque("cell")),
        "cell_ptr" => (vec![opaque("cell")], opaque("ptr")),
        "cell_str" => (vec![opaque("cell")], opt(text())),
        "ptr_of" => (vec![num()], opaque("ptr")),
        "null" => (vec![], opaque("ptr")),
        "is_null" => (vec![opaque("ptr")], boolean()),
        "files" => (vec![text()], list(text())),
        "read" | "beside" => (vec![text()], text()),
        "serve" => (vec![num()], stream(opaque("Socket"))),
        "stdin" => (vec![], stream(text())),
        "tail" | "watch" => (vec![text()], stream(text())),
        "json" | "json_text" => (vec![text()], json()),
        "image" => (vec![text()], opaque("Image")),
        "audio" => (vec![text()], opaque("Audio")),
        "video" => (vec![text()], opaque("Video")),
        "colour" => (vec![text()], colour()),
        "paint" => (vec![num(), num(), function(vec![num(), num()], colour())], opaque("Image")),
        "gauss" | "uniform" => (vec![num(), num()], dist(num())),
        "bernoulli" => (vec![num()], dist(boolean())),
        "seed" => (vec![num()], nil()),
        "ord" => (vec![text()], num()),
        "chr" => (vec![num()], text()),
        _ => return None,
    })
}

fn payload(t: &Ty) -> Option<&Ty> {
    if let Type::Dist(x) = &**t { Some(x) } else { None }
}

fn is_num_dist(t: &Ty) -> bool {
    payload(t).is_some_and(|x| **x == Type::Num)
}

/// A number, or a distribution or a column of them.
pub(crate) fn numbers(t: &Ty) -> bool {
    match &**t {
        Type::Dist(x) | Type::Col(x) => numeric(&widen(x)),
        _ => numeric(t),
    }
}

pub(crate) fn is_var(t: &Ty) -> bool {
    matches!(**t, Type::Var(_))
}

const TABLE_HINT: &str = "Table([{x: 1, y: 2}]) from rows, or Table({x: [1], y: [2]}) from columns";

impl Checker {
    pub(crate) fn builtin(&mut self, node: &Expr, name: &'static str, call: &Args) -> Ty {
        let args = &call.positional;
        if let Some((params, ret)) = simple(name) {
            self.no_names(node, name, call);
            if args.len() != params.len() {
                args.iter().for_each(|a| {
                    self.expr(a);
                });
                return self.error(node, format!("wanted {} arguments, got {}", params.len(), args.len()));
            }
            for (a, want) in args.iter().zip(&params) {
                self.wants(a, want, "argument");
            }
            return ret;
        }
        let rows = self.w.rows.take().filter(|_| name == "Table");
        let types: Vec<Ty> = args
            .iter()
            .map(|a| {
                let t = self.expect_type(a, rows.as_ref());
                self.resolve(&t)
            })
            .collect();
        // A constrained number is a number to every builtin.
        let plain: Vec<Ty> = types.iter().map(widen).collect();
        if !matches!(name, "slider" | "observe" | "connect") {
            self.no_names(node, name, call);
        }
        let one = if let [t] = &plain[..] { Some(t) } else { None };
        match name {
            "print" => nil(),
            "fail" => {
                if types.len() != 1 {
                    return self.error(node, "fail wants one message");
                }
                self.expect(&args[0], &types[0], &text(), "fail");
                // It never returns, so it fits wherever it is written.
                var()
            }
            "json_of" => match one {
                Some(_) => json(),
                None => self.error(node, "json_of wants one value"),
            },
            "str" if plain.len() == 2 => {
                if !numeric(&plain[0]) && !is_var(&plain[0]) {
                    let shown = self.pretty(&plain[0]);
                    return self.error(node, format!("str wants a number before its decimal places, got {shown}"));
                }
                self.expect(&args[1], &types[1], &num(), "str's places");
                text()
            }
            "str" => match one {
                Some(_) => text(),
                None => self.error(node, "str wants (value) or (number, places)"),
            },
            "num" => match one {
                Some(t) if matches!(**t, Type::Num | Type::Str | Type::Var(_)) => num(),
                _ => self.error(node, "num wants a number or a string"),
            },
            "len" => match one.map(|t| &**t) {
                Some(
                    Type::List(_) | Type::Record(_) | Type::Map(..) | Type::Set(_) | Type::Table(_) | Type::Col(_)
                    | Type::Str | Type::Var(_),
                ) => num(),
                _ => self.error(node, "len wants a list, string, record, map, set, table or column"),
            },
            // A type parameter may well be a record. `fn insert[R](row: R)` is
            // how a function accepts any shape, so the run settles it.
            "fields" => match one.map(|t| &**t) {
                Some(Type::Record(_) | Type::Table(_) | Type::Param(..) | Type::Var(_)) => list(text()),
                _ => self.error(node, "fields wants a record"),
            },
            "range" => {
                if !(1..=3).contains(&plain.len()) || plain.iter().any(|t| **t != Type::Num && !is_var(t)) {
                    return self.error(node, "range wants one to three numbers");
                }
                list(num())
            }
            "rgb" => {
                if !(3..=4).contains(&plain.len()) || plain.iter().any(|t| **t != Type::Num && !is_var(t)) {
                    return self.error(node, "rgb wants three or four numbers, each 0 to 255");
                }
                opaque("Colour")
            }
            "min" | "max" => {
                if types.len() < 2 {
                    let hint = format!("xs.{name}() for a list");
                    return self.error_try(node, format!("{name} wants two or more numbers"), hint);
                }
                // The first with a unit says which one the rest have to be in.
                let want = plain.iter().find(|t| matches!(***t, Type::Quantity(_))).cloned().unwrap_or_else(num);
                for (a, t) in args.iter().zip(&types) {
                    self.expect(a, t, &want, name);
                }
                want
            }
            "abs" | "floor" => match one {
                Some(t) if numbers(t) => t.clone(),
                Some(t) if is_var(t) => num(),
                Some(t) => {
                    let shown = self.pretty(t);
                    self.error(node, format!("wanted num or Dist[num], got {shown}"))
                }
                None => self.error(node, "wanted 1 argument"),
            },
            "round" => {
                let ([t] | [t, _]) = &plain[..] else {
                    return self.error(node, "round wants (value) or (value, places)");
                };
                if !numbers(t) && !is_var(t) {
                    let shown = self.pretty(t);
                    return self.error(node, format!("round wants num or Dist[num], got {shown}"));
                }
                if let [_, places] = &types[..] {
                    self.expect(&args[1], places, &num(), "round's places");
                }
                if is_var(t) { num() } else { t.clone() }
            }
            "Map" => {
                if !args.is_empty() {
                    if let Some(Type::List(pair)) = one.map(|t| &**t) {
                        if let Type::Tuple(parts) = &*self.resolve(pair) {
                            if let [k, v] = &parts[..] {
                                self.keyable(node.into(), k, "map key");
                                return Rc::new(Type::Map(k.clone(), v.clone()));
                            }
                        }
                    }
                    let hint = "Map(), Map(keys.zip(values)), or let m: Map[str, num] = {a: 1}";
                    return self.error_try(node, "Map wants a list of (key, value) pairs, or nothing", hint);
                }
                Rc::new(Type::Map(var(), var()))
            }
            "Set" => match (&types[..], one.map(|t| &**t)) {
                ([], _) => Rc::new(Type::Set(var())),
                (_, Some(Type::List(x))) => {
                    self.keyable(node.into(), x, "set element");
                    Rc::new(Type::Set(x.clone()))
                }
                (_, Some(Type::Var(_))) => Rc::new(Type::Set(var())),
                _ => self.error(node, "Set wants nothing, or one list to start from"),
            },
            "Table" => self.table_of(node, &types),
            "Column" => match one.map(|t| &**t) {
                Some(Type::List(x)) => Rc::new(Type::Col(x.clone())),
                Some(Type::Var(_)) => Rc::new(Type::Col(var())),
                _ => self.error_try(node, "Column wants one list", "Column([1, 2, 3]) * 2"),
            },
            "connect" => self.connect(node, call, &types),
            "slider" => self.slider(node, call, &types),
            _ => self.chance(node, name, call, &types),
        }
    }

    fn no_names(&mut self, node: &Expr, name: &str, call: &Args) {
        if !call.named.is_empty() {
            self.error(node, format!("{name} does not take named arguments"));
            call.named.iter().for_each(|(_, v)| {
                self.expr(v);
            });
        }
    }

    fn table_of(&mut self, node: &Expr, types: &[Ty]) -> Ty {
        let row = match types {
            [] => Some(var()),
            [t] => match &**t {
                Type::Var(_) => Some(var()),
                Type::List(x) => {
                    let x = self.resolve(x);
                    matches!(*x, Type::Record(_) | Type::Param(..) | Type::Var(_)).then_some(x)
                }
                Type::Record(r) if !r.fields.is_empty() => {
                    let column = |f: &Field| match &*open(&f.ty) {
                        Type::List(x) | Type::Col(x) => Some(Field { ty: x.clone(), ..f.clone() }),
                        _ => None,
                    };
                    let fields: Option<Vec<Field>> = r.fields.iter().map(column).collect();
                    fields.map(|fields| Rc::new(Type::Record(RecordType { fields })))
                }
                _ => None,
            },
            _ => None,
        };
        match row {
            Some(row) => Rc::new(Type::Table(row)),
            None => self.error_try(node, "Table wants a list of records, or a record of columns", TABLE_HINT),
        }
    }

    fn connect(&mut self, node: &Expr, call: &Args, types: &[Ty]) -> Ty {
        let [host, port] = types else {
            let hint = "connect(\"127.0.0.1\", 8080, timeout: 5s)";
            return self.error_try(node, "connect wants (host, port)", hint);
        };
        self.expect(&call.positional[0], host, &text(), "connect's host");
        self.expect(&call.positional[1], port, &num(), "connect's port");
        for (name, value) in &call.named {
            match name.as_str() {
                "timeout" => self.wants(value, &dur(), "connect's timeout"),
                "tls" => self.wants(value, &boolean(), "connect's tls"),
                _ => {
                    self.expr(value);
                    let message = format!("connect has no argument '{name}'");
                    return self.error_try(node, message, "timeout: 5s, tls: true");
                }
            }
        }
        opaque("Socket")
    }

    fn slider(&mut self, node: &Expr, call: &Args, types: &[Ty]) -> Ty {
        let [low, high] = types else { return self.error(node, "slider wants a minimum and maximum") };
        self.expect(&call.positional[0], low, &num(), "slider minimum");
        self.expect(&call.positional[1], high, &num(), "slider maximum");
        for (name, value) in &call.named {
            match name.as_str() {
                "value" | "step" => self.wants(value, &num(), &format!("slider {name}")),
                "label" => self.wants(value, &text(), "slider label"),
                _ => {
                    self.expr(value);
                    self.error(value, format!("slider has no argument '{name}'"));
                }
            }
        }
        num()
    }

    /// The builtins over distributions.
    fn chance(&mut self, node: &Expr, name: &str, call: &Args, types: &[Ty]) -> Ty {
        const OBSERVE: &str = "observe(d, 0.3, sd: 0.1)";
        let args = &call.positional;
        let one = if let [t] = types { Some(t) } else { None };
        if one.is_some_and(is_var) && !matches!(name, "observe" | "given") {
            return match name {
                "choice" => dist(var()),
                "sample" => var(),
                "hist" | "boxplot" | "density" => Rc::new(Type::View),
                _ => num(),
            };
        }
        match name {
            "choice" => match one.map(|t| &**t) {
                Some(Type::List(x)) => dist(x.clone()),
                _ => self.error(node, "choice wants a list"),
            },
            "sample" => match one.and_then(payload) {
                Some(x) => x.clone(),
                None => self.error(node, "sample wants a distribution"),
            },
            "ess" => match one.and_then(payload) {
                Some(_) => num(),
                None => self.error(node, "ess wants one distribution"),
            },
            "mean" | "sd" => {
                if let Some(x) = one.and_then(payload).filter(|x| numeric(x)) {
                    return x.clone();
                }
                let held = one.and_then(|t| if let Type::List(x) | Type::Col(x) = &**t { Some(self.resolve(x)) } else { None });
                if let Some(x) = held.as_ref().map(widen).filter(|x| numeric(x) || is_var(x)) {
                    return if is_var(&x) { num() } else { x };
                }
                let shown = types.first().map_or_else(|| "nothing".into(), |t| self.pretty(t));
                let message = format!("{name} wants num[], Column[num] or Dist[num], got {shown}");
                match (one.map(|t| &**t), held.as_deref()) {
                    (Some(Type::List(_)), Some(Type::Opt(_))) => {
                        self.error_try(node, message, format!("{name}(xs.compact()), which leaves out what is missing"))
                    }
                    (_, Some(Type::Opt(_))) => {
                        let hint = format!("{name}(xs.list().compact()), which leaves out what is missing");
                        self.error_try(node, message, hint)
                    }
                    _ => self.error(node, message),
                }
            }
            "p" | "prob" => match one {
                Some(t) if **t == Type::Bool || payload(t).is_some_and(|x| **x == Type::Bool) => num(),
                _ => self.error(node, "p wants a boolean-valued distribution, like p(d > 3)"),
            },
            "given" => {
                let ([d, cond], true) = (types, types.first().is_some_and(|t| payload(t).is_some())) else {
                    return self.error(node, "given wants (distribution, condition)");
                };
                self.expect(&args[1], cond, &dist(boolean()), "given's condition");
                d.clone()
            }
            "observe" => {
                let [d, value] = types else {
                    return self.error_try(node, "observe wants (distribution, value)", OBSERVE);
                };
                self.expect(&args[0], d, &dist(num()), "observe's distribution");
                self.expect(&args[1], value, &num(), "observe's value");
                for (name, value) in &call.named {
                    if name != "sd" {
                        self.expr(value);
                        return self.error_try(node, format!("observe has no argument '{name}'"), OBSERVE);
                    }
                    self.wants(value, &num(), "observe's sd");
                }
                dist(boolean())
            }
            // hist, boxplot and density.
            _ => {
                if one.and_then(payload).is_none() {
                    return self.error(node, format!("{name} wants a distribution"));
                }
                if name != "hist" && !one.is_some_and(is_num_dist) {
                    return self.error(node, format!("{name} wants a numeric distribution"));
                }
                Rc::new(Type::View)
            }
        }
    }
}
