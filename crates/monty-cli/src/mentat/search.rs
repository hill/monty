//! What could go at a hole. A name is put forward because its type looks
//! right, and only offered once the program with it in place still checks.

use super::shape::Site;
use super::Read;
use crate::lsp::analysis::Analysis;
use crate::lsp::members::{members, Kind};
use monty_check::algebra::{self, contains_param, substitute, Subst};
use monty_check::print;
use monty_check::types::FnType;
use monty_check::{HoleFact, Name, OccKind, Ty, Type};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How many names are tried at one hole, and for how long.
const TRIED: usize = 400;
const PATIENCE: Duration = Duration::from_secs(3);
/// How many compositions a step of a path carries to the next.
const FRONTIER: usize = 400;

pub struct Candidate {
    pub expression: String,
    pub ty: String,
    pub kind: &'static str,
    pub rank: u32,
    pub reason: String,
    /// Whether it has the type wanted, and not one that turns into it.
    exact: bool,
}

impl Candidate {
    pub fn json(&self, at: &str) -> Value {
        json!({
            "expression": self.expression,
            "type": self.ty,
            "kind": self.kind,
            "rank": self.rank,
            "reason": self.reason,
            "edit": edit(at, &self.expression),
        })
    }
}

fn edit(at: &str, text: &str) -> Value {
    json!({"at": at, "kind": "replace-expression", "text": text})
}

/// The names a hole can see, the nearest last. An inner name hides an outer
/// one that reads the same.
pub fn scope(hole: &HoleFact) -> Vec<(Name, Ty)> {
    let mut seen = HashSet::new();
    let mut out: Vec<_> = hole.scope.iter().rev().filter(|(n, _)| seen.insert(n.clone())).cloned().collect();
    out.reverse();
    out
}

fn is_value(ty: &Ty) -> bool {
    !matches!(**ty, Type::Fn(_) | Type::Module(_) | Type::Service(_) | Type::Layer(_)) && !super::types::unknown(ty)
}

fn fits(ty: &Ty, required: &Ty) -> bool {
    !super::types::unknown(ty) && Subst::default().assignable(ty, required)
}

/// Gives a generic function type variables of its own.
fn opened(f: &FnType) -> (Vec<Ty>, Ty) {
    if f.tyvars.is_empty() {
        return (f.params.clone(), f.ret.clone());
    }
    let mapping = f.tyvars.iter().map(|v| (v.clone(), algebra::var())).collect();
    (f.params.iter().map(|p| substitute(p, &mapping)).collect(), substitute(&f.ret, &mapping))
}

/// Something to pass along, and the bare name it goes by.
struct Given {
    expression: String,
    name: String,
    ty: Ty,
}

/// The fields of a record or the columns of a table.
fn fields(ty: &Ty) -> Vec<(Name, Ty, &'static str)> {
    let wide = algebra::widen(ty);
    match &*wide {
        Type::Record(r) => r.fields.iter().map(|f| (f.name.clone(), f.ty.clone(), "field")).collect(),
        Type::Table(row) => match &*algebra::widen(row) {
            Type::Record(r) => {
                let column = |t: &Ty| Ty::new(Type::Col(algebra::widen(t)));
                r.fields.iter().map(|f| (f.name.clone(), column(&f.ty), "column")).collect()
            }
            _ => vec![],
        },
        _ => vec![],
    }
}

/// A call whose arguments all come from what is at hand, or None when
/// something it wants is missing. One value given twice over is seldom what
/// a function from a package is for, so only the program's own may have it.
fn call(callee: &str, f: &FnType, required: &Ty, given: &[Given], again: bool) -> Option<(String, Ty)> {
    let (params, ret) = opened(f);
    let mut subst = Subst::default();
    // A result that is any type at all fits everywhere and says nothing.
    if matches!(&*ret, Type::Var(_)) {
        return None;
    }
    let mut used: HashSet<&str> = HashSet::new();
    let mut arguments = Vec::new();
    for (i, param) in params.iter().take(f.required()).enumerate() {
        let wanted = f.meta.names.get(i).map_or("", |n| n);
        let score = |g: &Given| (g.name != wanted, used.contains(g.expression.as_str()), g.expression != g.name);
        let mut fitting: Vec<&Given> = given.iter().rev().collect();
        fitting.sort_by_key(|g| score(g));
        // A function goes only where a function is asked for by name.
        let callable = matches!(**param, Type::Fn(_));
        let found = fitting.into_iter().filter(|g| callable == matches!(*g.ty, Type::Fn(_))).find(|g| {
            let mark = subst.mark();
            let ok = subst.assignable(&g.ty, param);
            if !ok {
                subst.rollback(mark);
            }
            ok
        })?;
        if !used.insert(&found.expression) && !again {
            return None;
        }
        arguments.push(found.expression.clone());
    }
    let ret = subst.resolve(&ret);
    let ok = subst.assignable(&ret, required);
    ok.then(|| (format!("{callee}({})", arguments.join(", ")), ret))
}

/// The program with other text at a hole.
pub fn filled(a: &Analysis, site: Site, text: &str) -> Option<String> {
    let at = a.program.at(site.0, site.1);
    (a.program.chars.get(at) == Some(&'?'))
        .then(|| format!("{}{text}{}", a.program.text(0, at), a.program.text(at + 1, a.program.chars.len())))
}

/// Checks candidates in place, until one has cost too much.
struct Trial<'a> {
    read: &'a Read,
    hole: &'a HoleFact,
    /// How often each mistake is there already.
    known: HashMap<(u32, String), usize>,
    until: Instant,
    left: usize,
}

impl<'a> Trial<'a> {
    fn new(read: &'a Read, hole: &'a HoleFact) -> Self {
        let known = mistakes(&read.analysis);
        Trial { read, hole, known, until: Instant::now() + PATIENCE, left: TRIED }
    }

    /// None once there is no time left to say.
    fn passes(&mut self, text: &str) -> Option<bool> {
        if self.left == 0 || Instant::now() > self.until {
            return None;
        }
        self.left -= 1;
        let a = &self.read.analysis;
        let Some(source) = filled(a, (self.hole.pos.line, self.hole.pos.col), text) else { return Some(true) };
        let Ok(tried) = Analysis::with(a.loader().clone(), a.program.with(source)) else { return Some(false) };
        let same = mistakes(&tried).iter().all(|(m, n)| self.known.get(m).is_some_and(|k| k >= n));
        Some(same && tried.checked.holes.len() < a.checked.holes.len())
    }
}

fn mistakes(a: &Analysis) -> HashMap<(u32, String), usize> {
    let mut out = HashMap::new();
    for f in a.findings.iter().filter(|f| f.severity == crate::lint::Severity::Error) {
        *out.entry((f.line, f.message.clone())).or_default() += 1;
    }
    out
}

/// Expressions that fit a hole, the likeliest first, and whether that is all
/// of them.
pub fn candidates(read: &Read, hole: &HoleFact, inside: Option<&str>) -> (Vec<Candidate>, bool) {
    let a = &read.analysis;
    let required = &hole.required;
    let anything = super::types::unknown(required);
    let names = scope(hole);
    let mut out: Vec<Candidate> = Vec::new();
    let mut offer = |expression: String, ty: &Ty, kind, rank, reason: String| {
        if out.iter().all(|c| c.expression != expression) {
            let exact = algebra::widen(ty) == algebra::widen(required);
            out.push(Candidate { expression, ty: a.pretty(ty), kind, rank, reason, exact });
        }
    };

    let mut given = Vec::new();
    for (name, ty) in names.iter().filter(|(n, t)| is_value(t) || matches!(**t, Type::Fn(_)) && Some(&**n) != inside) {
        given.push(Given { expression: name.to_string(), name: name.to_string(), ty: ty.clone() });
        for (field, inner, _) in fields(ty) {
            given.push(Given { expression: format!("{name}.{field}"), name: field.to_string(), ty: inner });
        }
    }
    for (name, ty) in &names {
        if fits(ty, required) && (is_value(ty) || !anything) && Some(&**name) != inside {
            offer(name.to_string(), ty, "local", 0, "exact value in scope".to_string());
        }
        for (field, inner, what) in fields(ty) {
            if fits(&inner, required) {
                offer(format!("{name}.{field}"), &inner, "field", 1, format!("{what} of {name}"));
            }
            for (deeper, inner, what) in fields(&inner) {
                if fits(&inner, required) {
                    offer(format!("{name}.{field}.{deeper}"), &inner, "field", 1, format!("{what} of {name}.{field}"));
                }
            }
        }
    }
    for text in literals(required) {
        offer(text, required, "literal", 2, "one of the values it may have".to_string());
    }
    if !anything {
        for (name, ty) in names.iter().filter(|(n, _)| Some(&**n) != inside) {
            let Type::Fn(f) = &**ty else { continue };
            let Some((text, ret)) = call(name, f, required, &given, true) else { continue };
            match f.required() {
                0 => offer(text, &ret, "call", 2, "call with no required arguments".to_string()),
                _ => offer(text, &ret, "call", 3, "call from values in scope".to_string()),
            }
        }
        for g in &given {
            let element = match &*g.ty {
                Type::List(t) | Type::Col(t) => t,
                _ => continue,
            };
            for (name, ty) in names.iter().filter(|(n, _)| Some(&**n) != inside) {
                let Type::Fn(f) = &**ty else { continue };
                let (params, ret) = opened(f);
                if f.required() != 1 || matches!(*ret, Type::Var(_)) || !Subst::default().assignable(element, &params[0]) {
                    continue;
                }
                let text = format!("{}.map({name})", g.expression);
                let ret = algebra::list(ret);
                let reason = format!("{name} of each one in {}", g.expression);
                match &**required {
                    Type::Table(row) if fits(&ret, &algebra::list(row.clone())) => {
                        offer(format!("Table({text})"), required, "map", 3, reason);
                    }
                    _ if fits(&ret, required) => offer(text, &ret, "map", 3, reason),
                    _ => {}
                }
            }
        }
        for (service, op, ty) in operations(a) {
            let Type::Fn(f) = &*ty else { continue };
            if let Some((text, ret)) = call(&format!("{service}.{op}"), f, required, &given, true) {
                offer(text, &ret, "operation", 4, format!("operation of the service {service}"));
            }
        }
        for (text, ty) in dimensions(required, &given) {
            offer(text, &ty, "arithmetic", 5, "the units work out".to_string());
        }
        for g in &given {
            if matches!(*g.ty, Type::Json) && !matches!(**required, Type::Json) && !contains_param(required) {
                let text = format!("({} as {})", g.expression, a.pretty(required));
                offer(text, required, "conversion", 6, format!("{} checked as it is read", g.expression));
            }
        }
        for (alias, module) in a.modules() {
            for (name, b) in &module.values {
                let place = format!("{alias}.{name}");
                match &*b.ty {
                    Type::Fn(f) => {
                        if let Some((text, ret)) = call(&place, f, required, &given, false) {
                            offer(text, &ret, "call", 7, format!("function of {alias}"));
                        }
                    }
                    _ if is_value(&b.ty) && fits(&b.ty, required) => {
                        offer(place, &b.ty, "value", 7, format!("value of {alias}"));
                    }
                    _ => {}
                }
            }
        }
        for g in &given {
            for m in members(a, &g.ty).into_iter().filter(|m| m.kind == Kind::Method) {
                let bare = m.call.as_ref().is_none_or(|c| c.params.iter().all(|(_, text)| text.contains("?:")));
                if bare && returns(&m.text, required) {
                    let reason = format!("method of {}", g.expression);
                    offer(format!("{}.{}()", g.expression, m.name), required, "method", 8, reason);
                }
            }
        }
    }
    out.sort_by(|a, b| (a.rank, !a.exact, &a.expression).cmp(&(b.rank, !b.exact, &b.expression)));
    let mut trial = Trial::new(read, hole);
    let mut complete = true;
    out.retain(|c| match trial.passes(&c.expression) {
        Some(ok) => ok,
        None => {
            complete = false;
            false
        }
    });
    (out, complete)
}

/// One step of arithmetic that has the unit wanted. A plain number has too
/// many of these for the answer to mean anything.
fn dimensions(required: &Ty, given: &[Given]) -> Vec<(String, Ty)> {
    let bare = |t: &Ty| match &**t {
        Type::Refined(r) => algebra::widen(&r.base),
        _ => algebra::widen(t),
    };
    let wanted = bare(required);
    if !matches!(*wanted, Type::Quantity(_)) {
        return vec![];
    }
    let numbers: Vec<(&str, Ty)> =
        given.iter().map(|g| (g.expression.as_str(), bare(&g.ty))).filter(|(_, t)| algebra::numeric(t)).collect();
    let mut out = Vec::new();
    for (i, (a, x)) in numbers.iter().enumerate() {
        if algebra::multiply(&algebra::num(), x, -1) == wanted {
            out.push(format!("1 / {a}"));
        }
        for (j, (b, y)) in numbers.iter().enumerate().filter(|(j, _)| *j != i) {
            // A plain number leaves every unit as it was.
            let both = [x, y].iter().all(|t| matches!(***t, Type::Quantity(_)));
            if both && i < j && algebra::multiply(x, y, 1) == wanted {
                out.push(format!("{a} * {b}"));
            }
            if both && algebra::multiply(x, y, -1) == wanted {
                out.push(format!("{a} / {b}"));
            }
            if both && *x == wanted && *y == wanted {
                out.push(format!("{a} - {b}"));
            }
        }
    }
    out.into_iter().map(|text| (text, wanted.clone())).collect()
}

/// Every operation of every service the program names, with the name it uses.
fn operations(a: &Analysis) -> Vec<(String, Name, Ty)> {
    let mut services: Vec<(String, Ty)> = Vec::new();
    let known = a.checked.occs.iter().filter(|o| o.kind == OccKind::Value).map(|o| (o.name.to_string(), o.ty.clone()));
    let named = a.checked.names.iter().map(|(n, t, _)| (n.to_string(), t.clone()));
    for (name, ty) in named.chain(known) {
        if matches!(*ty, Type::Service(_)) && services.iter().all(|(_, t)| *t != ty) {
            services.push((name, ty));
        }
    }
    let ops = |(name, ty): (String, Ty)| match &*ty {
        Type::Service(s) => s.ops.iter().map(|(op, t)| (name.clone(), op.clone(), t.clone())).collect::<Vec<_>>(),
        _ => vec![],
    };
    services.into_iter().flat_map(ops).collect()
}

/// Whether a method as the guide writes it could give the type wanted. A
/// generic result might be anything, and the check in place settles it.
fn returns(text: &str, required: &Ty) -> bool {
    let Some((_, ret)) = text.rsplit_once("-> ") else { return false };
    let plain = match &**required {
        Type::Refined(r) => r.base.clone(),
        Type::Opt(t) => t.clone(),
        _ => required.clone(),
    };
    match ret.trim().trim_end_matches('?') {
        "num" => algebra::numeric(&plain),
        "str" => matches!(*plain, Type::Str),
        "bool" => matches!(*plain, Type::Bool),
        "nil" => false,
        _ => true,
    }
}

/// Calls of one argument, one around another, from a value in scope to the
/// type a hole wants.
pub fn paths(read: &Read, hole: &HoleFact, at: &str, inside: Option<&str>, depth: usize) -> (Vec<Value>, bool) {
    let a = &read.analysis;
    if super::types::unknown(&hole.required) {
        return (vec![], true);
    }
    let names = scope(hole);
    let unary = |name: String, ty: &Ty| match &**ty {
        Type::Fn(f) if f.required() == 1 => Some((name, f.clone())),
        _ => None,
    };
    let own: Vec<(String, FnType)> = names
        .iter()
        .filter(|(n, _)| Some(&**n) != inside)
        .filter_map(|(n, t)| unary(n.to_string(), t))
        .collect();
    let imported = a.modules().into_iter().flat_map(|(alias, module)| {
        let found: Vec<_> =
            module.values.iter().filter_map(|(n, b)| unary(format!("{alias}.{n}"), &b.ty)).collect();
        found
    });
    let mut complete = true;
    let mut found = Vec::new();
    for functions in [own.clone(), own.iter().cloned().chain(imported).collect()] {
        let start = names.iter().filter(|(_, t)| is_value(t)).map(|(n, t)| (n.to_string(), t.clone()));
        let mut frontier: Vec<(String, Ty)> = start.collect();
        for steps in 0..=depth {
            let mut next = Vec::new();
            for (expression, ty) in frontier {
                if fits(&ty, &hole.required) {
                    found.push((steps, expression, ty));
                    continue;
                }
                for (name, f) in functions.iter().filter(|_| steps < depth) {
                    let (params, ret) = opened(f);
                    let mut subst = Subst::default();
                    if subst.assignable(&ty, &params[0]) && !matches!(*ret, Type::Var(_)) {
                        next.push((format!("{name}({expression})"), subst.resolve(&ret)));
                    }
                }
            }
            complete &= next.len() <= FRONTIER;
            next.truncate(FRONTIER);
            frontier = next;
        }
        if !found.is_empty() {
            break;
        }
    }
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let mut trial = Trial::new(read, hole);
    found.retain(|(_, expression, _)| match trial.passes(expression) {
        Some(ok) => ok,
        None => {
            complete = false;
            false
        }
    });
    let shown = found.into_iter().map(|(steps, expression, ty)| {
        json!({"expression": expression, "type": a.pretty(&ty), "steps": steps, "edit": edit(at, &expression)})
    });
    (shown.collect(), complete)
}

/// The values of a type that has only a few.
fn literals(required: &Ty) -> Vec<String> {
    match &**required {
        Type::Lit(l) => vec![print::literal(l)],
        Type::Union(ls) => ls.iter().map(print::literal).collect(),
        Type::Opt(t) => literals(t),
        _ => vec![],
    }
}
