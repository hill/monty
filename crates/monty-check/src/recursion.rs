//! Which declared types hold themselves, and whether a value of one could ever
//! be finished.

use crate::types::{Knot, Name};
use monty_syntax::ast::{Stmt, StmtKind, TypeExpr};
use monty_syntax::format::type_source;
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

/// A declaration every mention of which goes through a knot.
pub(crate) struct Tie {
    pub knot: Rc<Knot>,
    /// Why no value could have the type, as a message and a hint.
    pub fault: Option<(String, String)>,
}

struct Decl<'a> {
    name: &'a str,
    vars: &'a [String],
    ty: &'a TypeExpr,
}

type Graph<'a> = FxHashMap<&'a str, Vec<&'a str>>;

/// The types a type mentions, with the arguments each is given.
fn mentions<'a>(t: &'a TypeExpr, out: &mut Vec<(&'a str, &'a [TypeExpr])>) {
    match t {
        TypeExpr::Named(n, _) => out.push((n, &[])),
        TypeExpr::App(n, args, _) => {
            out.push((n, args));
            args.iter().for_each(|a| mentions(a, out));
        }
        TypeExpr::List(x) | TypeExpr::Opt(x) | TypeExpr::Refined(x, _) => mentions(x, out),
        TypeExpr::Tuple(xs) => xs.iter().for_each(|x| mentions(x, out)),
        TypeExpr::Fn(params, ret) => {
            params.iter().for_each(|x| mentions(x, out));
            mentions(ret, out);
        }
        TypeExpr::Record(fields) => fields.iter().for_each(|f| mentions(&f.ty, out)),
        TypeExpr::And(a, b) => {
            mentions(a, out);
            mentions(b, out);
        }
        TypeExpr::Quantity(_) | TypeExpr::Lit(_) | TypeExpr::Union(_) => {}
    }
}

/// Whether a type leads back to `to`, by a path that stays out of `closed`.
fn reaches(graph: &Graph, from: &str, to: &str, closed: &FxHashSet<&str>) -> bool {
    let mut seen = FxHashSet::default();
    let mut left = vec![from];
    while let Some(at) = left.pop() {
        for next in graph.get(at).into_iter().flatten() {
            if *next == to {
                return true;
            }
            if !closed.contains(next) && seen.insert(*next) {
                left.push(next);
            }
        }
    }
    false
}

/// Whether some value of the type can be finished, given the declarations that
/// have one.
fn finite(t: &TypeExpr, declared: &Graph, filled: &FxHashSet<&str>) -> bool {
    let known = |n: &str| !declared.contains_key(n) || filled.contains(n);
    match t {
        TypeExpr::Named(n, _) => known(n),
        // A distribution has a value in it, where any other container can be empty.
        TypeExpr::App(n, args, _) if n == "Dist" => args.iter().all(|a| finite(a, declared, filled)),
        TypeExpr::App(n, ..) => known(n),
        TypeExpr::Refined(x, _) => finite(x, declared, filled),
        TypeExpr::Tuple(xs) => xs.iter().all(|x| finite(x, declared, filled)),
        TypeExpr::Record(fields) => fields.iter().all(|f| f.default.is_some() || finite(&f.ty, declared, filled)),
        TypeExpr::And(a, b) => finite(a, declared, filled) && finite(b, declared, filled),
        _ => true,
    }
}

/// The declaration a type is another name for, once `?` and constraints are
/// taken off.
fn alias(t: &TypeExpr) -> Option<&str> {
    match t {
        TypeExpr::Named(n, _) | TypeExpr::App(n, ..) => Some(n),
        TypeExpr::Opt(x) | TypeExpr::Refined(x, _) => alias(x),
        _ => None,
    }
}

fn takes_a_parameter(t: &TypeExpr, vars: &[String]) -> bool {
    let mut found = Vec::new();
    mentions(t, &mut found);
    let in_unit = |t: &TypeExpr| matches!(t, TypeExpr::Quantity(fs) if fs.iter().any(|(u, _)| vars.contains(u)));
    in_unit(t) || found.iter().any(|(n, _)| vars.iter().any(|v| v == n))
}

fn fault(d: &Decl, graph: &Graph, aliases: &Graph, filled: &FxHashSet<&str>) -> Option<(String, String)> {
    let open = FxHashSet::default();
    if reaches(aliases, d.name, d.name, &open) {
        let hint = format!("type {} = {{next: {}?}}", d.name, d.name);
        return Some((format!("{} is only another name for itself", d.name), hint));
    }
    if !filled.contains(d.name) {
        let way = match d.ty {
            TypeExpr::Record(fields) => fields.iter().find(|f| f.default.is_none() && !finite(&f.ty, graph, filled)),
            _ => None,
        };
        let hint = way.map_or_else(
            || format!("{}? or {}[] can end", d.name, d.name),
            |f| format!("{}: {}?", f.name, type_source(&f.ty)),
        );
        return Some((format!("{} always holds another {}, so no value of it could be finished", d.name, d.name), hint));
    }
    let mut found = Vec::new();
    mentions(d.ty, &mut found);
    let grows = |a: &TypeExpr| {
        let bare = matches!(a, TypeExpr::Named(n, _) if d.vars.contains(n));
        !bare && takes_a_parameter(a, d.vars)
    };
    let (name, _) = found
        .iter()
        .find(|(n, args)| args.iter().any(grows) && (*n == d.name || reaches(graph, n, d.name, &open)))?;
    let message = format!("{} holds {name} at a type that grows each time round", d.name);
    Some((message, format!("{name}[{}]", d.vars.join(", "))))
}

/// The declarations among `stmts` that need a knot. Records are tied first,
/// so an alias such as `type Kids = Tree[]` stays the list it reads as.
pub(crate) fn ties(stmts: &[Stmt]) -> FxHashMap<Name, Tie> {
    let decls: Vec<Decl> = stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Type { name, tyvars, ty } => Some(Decl { name, vars: tyvars, ty }),
            _ => None,
        })
        .collect();
    let names: FxHashSet<&str> = decls.iter().map(|d| d.name).collect();
    let mut graph = Graph::default();
    let mut aliases = Graph::default();
    for d in &decls {
        let mut found = Vec::new();
        mentions(d.ty, &mut found);
        found.retain(|(n, _)| names.contains(n) && !d.vars.iter().any(|v| v == n));
        graph.insert(d.name, found.iter().map(|(n, _)| *n).collect());
        aliases.insert(d.name, alias(d.ty).into_iter().filter(|n| names.contains(n)).collect());
    }
    let open = FxHashSet::default();
    let mut tied = FxHashSet::default();
    for d in &decls {
        let shaped = matches!(d.ty, TypeExpr::Record(_) | TypeExpr::And(..));
        if shaped && reaches(&graph, d.name, d.name, &open) {
            tied.insert(d.name);
        }
    }
    for d in &decls {
        if !tied.contains(d.name) && reaches(&graph, d.name, d.name, &tied) {
            tied.insert(d.name);
        }
    }
    let mut filled = FxHashSet::default();
    while let Some(d) = decls.iter().find(|d| !filled.contains(d.name) && finite(d.ty, &graph, &filled)) {
        filled.insert(d.name);
    }
    let mut blamed: Vec<&str> = Vec::new();
    let mut out = FxHashMap::default();
    for d in decls.iter().filter(|d| tied.contains(d.name)) {
        let vars = d.vars.iter().map(|v| v.as_str().into()).collect();
        let fault = fault(d, &graph, &aliases, &filled);
        // One mistake in a ring of types is reported once.
        let fresh = fault.is_some() && !blamed.iter().any(|b| reaches(&graph, b, d.name, &open));
        if fresh {
            blamed.push(d.name);
        }
        out.insert(d.name.into(), Tie { knot: Knot::new(d.name.into(), vars), fault: fault.filter(|_| fresh) });
    }
    out
}
