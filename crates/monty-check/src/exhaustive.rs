//! Coverage checking for match, by Maranget's usefulness algorithm.
//!
//! A pattern matrix covers a type when no value slips past every row. The same
//! question, asked of one arm against the arms above it, finds arms that can
//! never fire. A guard may fail, so a guarded arm stays out of the matrix, and
//! still gets a reachability query of its own.

use crate::algebra::{open, var, Subst};
use crate::print;
use crate::types::{Name, Ty, Type};
use monty_syntax::ast::{Arm, Lit, Pattern, PatternKind, Pos, Rest};
use rustc_hash::FxHashSet;
use std::rc::Rc;

/// A pattern without its bindings, guards and positions.
#[derive(Clone)]
enum Pat {
    Wild,
    Missing,
    Lit(Lit),
    Or(Rc<Vec<Pat>>),
    Record(Rc<Vec<(String, Pat)>>),
    List(Rc<Vec<Pat>>, bool),
    Tuple(Rc<Vec<Pat>>),
}

/// One way a value of the subject's type can be built. A column is covered
/// when every one of its constructors is.
enum Ctor {
    Missing,
    /// Any value an optional holds.
    Present,
    Lit(Lit),
    Record,
    Tuple,
    Len(usize),
    /// A list longer than every length the arms spell out.
    More(usize),
}

type Row = Vec<Pat>;

fn strip(t: &Ty) -> Ty {
    match &**t {
        Type::Refined(r) => strip(&r.base),
        Type::Rec(..) => strip(&open(t)),
        _ => t.clone(),
    }
}

fn norm(p: &Pattern) -> Pat {
    let all = |ps: &[Pattern]| Rc::new(ps.iter().map(norm).collect::<Vec<_>>());
    match &p.kind {
        PatternKind::Wild | PatternKind::Bind(_) => Pat::Wild,
        PatternKind::Missing => Pat::Missing,
        PatternKind::Lit(l) => Pat::Lit(l.clone()),
        PatternKind::Or(options) => Pat::Or(all(options)),
        PatternKind::Record(fields, _) => {
            Pat::Record(Rc::new(fields.iter().map(|(n, p)| (n.clone(), norm(p))).collect()))
        }
        PatternKind::List(items, rest) => Pat::List(all(items), rest.is_some()),
        PatternKind::Tuple(items) => Pat::Tuple(all(items)),
    }
}

/// A row whose head is an or-pattern, as one row per option.
fn expand(rows: &[Row]) -> Vec<Row> {
    let mut out = Vec::new();
    for row in rows {
        match &row[0] {
            Pat::Or(options) => {
                let split: Vec<Row> =
                    options.iter().map(|o| std::iter::once(o.clone()).chain(row[1..].iter().cloned()).collect()).collect();
                out.extend(expand(&split));
            }
            _ => out.push(row.clone()),
        }
    }
    out
}

/// The constructors of a column, or None when there is no end of them. The
/// rows are already expanded.
fn constructors(t: &Ty, rows: &[Row]) -> Option<Vec<Ctor>> {
    Some(match &*strip(t) {
        Type::Opt(_) | Type::Missing => vec![Ctor::Missing, Ctor::Present],
        Type::Bool => vec![Ctor::Lit(Lit::Bool(true)), Ctor::Lit(Lit::Bool(false))],
        Type::Lit(l) => vec![Ctor::Lit(l.clone())],
        Type::Union(ls) => ls.iter().cloned().map(Ctor::Lit).collect(),
        Type::Record(_) => vec![Ctor::Record],
        Type::Tuple(_) => vec![Ctor::Tuple],
        Type::List(_) => {
            let longest = rows.iter().map(|r| if let Pat::List(items, _) = &r[0] { items.len() } else { 0 }).max();
            let longest = longest.unwrap_or(0);
            (0..=longest).map(Ctor::Len).chain([Ctor::More(longest + 1)]).collect()
        }
        _ => return None,
    })
}

fn parts(ctor: &Ctor, t: &Ty) -> Vec<Ty> {
    match (ctor, &*strip(t)) {
        (Ctor::Present, Type::Opt(inner)) => vec![inner.clone()],
        (Ctor::Present, _) => vec![var()],
        (Ctor::Record, Type::Record(r)) => r.fields.iter().map(|f| f.ty.clone()).collect(),
        (Ctor::Tuple, Type::Tuple(ts)) => ts.clone(),
        (Ctor::Len(n) | Ctor::More(n), Type::List(x)) => vec![x.clone(); *n],
        (Ctor::Len(n) | Ctor::More(n), _) => (0..*n).map(|_| var()).collect(),
        _ => vec![],
    }
}

/// The sub-row a pattern contributes under a constructor, or None.
fn specialise(p: &Pat, ctor: &Ctor, t: &Ty, width: usize) -> Option<Row> {
    match (ctor, p) {
        (_, Pat::Wild) => Some(vec![Pat::Wild; width]),
        (Ctor::Missing, Pat::Missing) => Some(vec![]),
        (Ctor::Missing, _) | (Ctor::Present, Pat::Missing) => None,
        (Ctor::Present, p) => Some(vec![p.clone()]),
        (Ctor::Lit(want), Pat::Lit(got)) if want == got => Some(vec![]),
        (Ctor::Record, Pat::Record(fields)) => {
            let Type::Record(r) = &*strip(t) else { return None };
            let find = |name: &Name| fields.iter().find(|(n, _)| **n == **name).map_or(Pat::Wild, |(_, p)| p.clone());
            Some(r.fields.iter().map(|f| find(&f.name)).collect())
        }
        (Ctor::Tuple, Pat::Tuple(items)) => Some(items.to_vec()),
        (Ctor::Len(_) | Ctor::More(_), Pat::List(items, rest)) => {
            let fits = match (ctor, rest) {
                (Ctor::Len(n), false) => items.len() == *n,
                (_, false) => false,
                (_, true) => items.len() <= width,
            };
            fits.then(|| {
                let mut row = items.to_vec();
                row.resize(width, Pat::Wild);
                row
            })
        }
        _ => None,
    }
}

fn pattern(kind: PatternKind) -> Pattern {
    Pattern { pos: Pos::default(), kind }
}

/// The witness for one constructor. Its arguments are witnesses already.
fn render(ctor: &Ctor, t: &Ty, subs: Vec<Pattern>) -> Pattern {
    pattern(match ctor {
        Ctor::Missing => PatternKind::Missing,
        Ctor::Present => match subs.into_iter().next() {
            // A bare _ would read as any value, missing included, which is the
            // case the arms did cover.
            None | Some(Pattern { kind: PatternKind::Wild, .. }) => PatternKind::Bind("a present value".into()),
            Some(p) => p.kind,
        },
        Ctor::Lit(l) => PatternKind::Lit(l.clone()),
        Ctor::Record => {
            let Type::Record(r) = &*strip(t) else { return pattern(PatternKind::Wild) };
            // A field the arms already cover says nothing about why they miss.
            let shown: Vec<_> = r
                .fields
                .iter()
                .zip(subs)
                .filter(|(_, p)| p.kind != PatternKind::Wild)
                .map(|(f, p)| (f.name.to_string(), p))
                .collect();
            if shown.is_empty() { PatternKind::Wild } else { PatternKind::Record(shown, None) }
        }
        Ctor::Tuple => PatternKind::Tuple(subs),
        Ctor::Len(_) => PatternKind::List(subs, None),
        Ctor::More(_) => PatternKind::List(subs, Some(Rest { pos: Pos::default(), name: String::new() })),
    })
}

/// A literal no row mentions, as the witness for a column with no end.
fn fresh_literal(t: &Ty, rows: &[Row]) -> Pattern {
    let seen: FxHashSet<Key> =
        rows.iter().filter_map(|r| if let Pat::Lit(l) = &r[0] { Some(key(l)) } else { None }).collect();
    let found = match &*strip(t) {
        _ if seen.is_empty() => None,
        Type::Num | Type::Quantity(_) => (0..).map(|n| Lit::Num(n as f64)).find(|l| !seen.contains(&key(l))),
        Type::Str => ["x", "y", "z"].into_iter().map(|s| Lit::Str(s.into())).find(|l| !seen.contains(&key(l))),
        _ => None,
    };
    pattern(found.map_or(PatternKind::Wild, PatternKind::Lit))
}

/// A literal as something to look up.
#[derive(PartialEq, Eq, Hash)]
enum Key<'a> {
    Num(u64),
    Str(&'a str),
    Bool(bool),
    Dur(u64),
}

fn key(l: &Lit) -> Key<'_> {
    // Adding 0 makes the two zeros one, as `==` has them.
    match l {
        Lit::Num(n) => Key::Num((n + 0.0).to_bits()),
        Lit::Str(s) => Key::Str(s),
        Lit::Bool(b) => Key::Bool(*b),
        Lit::Dur(d) => Key::Dur((d + 0.0).to_bits()),
    }
}

/// The literals of a pattern that is one, or a choice of them.
fn literals<'a>(p: &'a Pattern, out: &mut Vec<Key<'a>>) -> bool {
    match &p.kind {
        PatternKind::Lit(l) => {
            out.push(key(l));
            true
        }
        PatternKind::Or(options) => options.iter().all(|o| literals(o, out)),
        _ => false,
    }
}

/// A witness row that matches the query and none of the rows, or None.
fn useful(rows: &[Row], query: &[Pat], types: &[Ty]) -> Option<Vec<Pattern>> {
    let Some(t) = types.first() else {
        return rows.is_empty().then(Vec::new);
    };
    let rows = expand(rows);
    let ctor = match &query[0] {
        Pat::Or(options) => {
            return options.iter().find_map(|o| {
                let q: Row = std::iter::once(o.clone()).chain(query[1..].iter().cloned()).collect();
                useful(&rows, &q, types)
            });
        }
        Pat::Wild => {
            // Where no arm looks inside a type that holds itself there is
            // nothing to find there, and no end to looking.
            let plain = matches!(**t, Type::Rec(..)) && rows.iter().all(|r| matches!(r[0], Pat::Wild));
            if let Some(all) = constructors(t, &rows).filter(|_| !plain) {
                return all.iter().find_map(|c| try_ctor(&rows, query, types, c));
            }
            let rest: Vec<Row> =
                rows.iter().filter(|r| matches!(r[0], Pat::Wild)).map(|r| r[1..].to_vec()).collect();
            let mut witness = useful(&rest, &query[1..], &types[1..])?;
            witness.insert(0, fresh_literal(t, &rows));
            return Some(witness);
        }
        Pat::Missing => Ctor::Missing,
        _ if matches!(&*strip(t), Type::Opt(_) | Type::Missing) => Ctor::Present,
        Pat::Lit(l) => Ctor::Lit(l.clone()),
        Pat::Tuple(_) => Ctor::Tuple,
        Pat::List(items, true) => Ctor::More(items.len()),
        Pat::List(items, false) => Ctor::Len(items.len()),
        Pat::Record(_) => Ctor::Record,
    };
    try_ctor(&rows, query, types, &ctor)
}

fn try_ctor(rows: &[Row], query: &[Pat], types: &[Ty], ctor: &Ctor) -> Option<Vec<Pattern>> {
    let t = &types[0];
    let sub_types = parts(ctor, t);
    let width = sub_types.len();
    let under = |row: &[Pat]| {
        let mut sub = specialise(&row[0], ctor, t, width)?;
        sub.extend_from_slice(&row[1..]);
        Some(sub)
    };
    let new_rows: Vec<Row> = rows.iter().filter_map(|r| under(r)).collect();
    let new_types: Vec<Ty> = sub_types.into_iter().chain(types[1..].iter().cloned()).collect();
    let mut witness = useful(&new_rows, &under(query)?, &new_types)?;
    let rest = witness.split_off(width);
    let mut out = vec![render(ctor, t, witness)];
    out.extend(rest);
    Some(out)
}

/// A value the arms miss, as source, and the arms that can never fire.
pub fn check_match(subject: &Ty, arms: &[Arm], subst: &Subst) -> (Option<String>, Vec<usize>) {
    let types = [subst.resolve(subject)];
    let mut unreachable = Vec::new();
    let mut covering: Vec<Row> = Vec::new();
    // Only the same literal, or a pattern that is no literal, can take a
    // literal's value first. So a long run of them needs no matrix.
    let mut taken = FxHashSet::default();
    let mut others: Vec<Row> = Vec::new();
    for (i, arm) in arms.iter().enumerate() {
        let query = vec![norm(&arm.pattern)];
        let mut written = Vec::new();
        let plain = literals(&arm.pattern, &mut written);
        let reached = if plain {
            written.iter().any(|k| !taken.contains(k)) && useful(&others, &query, &types).is_some()
        } else {
            useful(&covering, &query, &types).is_some()
        };
        if !reached {
            unreachable.push(i);
        }
        if arm.guard.is_none() {
            if plain {
                taken.extend(written);
            } else {
                others.push(query.clone());
            }
            covering.push(query);
        }
    }
    let witness = useful(&covering, &[Pat::Wild], &types);
    (witness.map(|w| print::pattern(&w[0])), unreachable)
}
