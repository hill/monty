//! `as`: untyped data into types. A conversion walks the type, fills in
//! defaults, turns absent optionals into missing, refuses silent coercions
//! and reports every issue with its path.

use crate::code::{CastSite, Closure, Globals, Proto};
use crate::compile::{lit, predicate};
use crate::json::plain;
use crate::machine::{table, Machine};
use crate::ops::eq;
use crate::types::{literal, union};
use crate::value::{Col, Dist, DistSamples, Json, Key, List, Map, Shape, Table};
use crate::{Error, Result, Value};
use monty_check::algebra::open;
use monty_check::types::{RecordType, Refinement};
use monty_check::{Ty, Type};
use monty_syntax::ast::{Expr, Lit};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Compiled constraints, by the predicate and the shape of the record it
/// reads. Each holds its expression, so the address it is found by stays
/// taken.
pub struct Predicates {
    globals: Rc<Globals>,
    seen: HashMap<(usize, usize), (Rc<Proto>, Rc<Expr>)>,
}

impl Default for Predicates {
    fn default() -> Self {
        Predicates { globals: Globals::new("", None), seen: HashMap::new() }
    }
}

/// Where a value sits in the data. It lives on the Rust stack and becomes
/// text only when something is wrong there.
enum Path<'a> {
    Root,
    Field(&'a Path<'a>, &'a str),
    Index(&'a Path<'a>, usize),
}

impl Path<'_> {
    fn text(&self) -> String {
        match self {
            Path::Root => String::new(),
            Path::Field(up, name) => match up.text() {
                up if up.is_empty() => name.to_string(),
                up => format!("{up}.{name}"),
            },
            Path::Index(up, i) => format!("{}[{i}]", up.text()),
        }
    }

    fn issue(&self, message: String) -> Issue {
        Issue { path: self.text(), message, unevaluated: false }
    }
}

#[derive(Clone, Copy)]
enum Data<'a> {
    Value(&'a Value),
    Json(&'a Json),
}

struct Issue {
    path: String,
    message: String,
    /// The constraint broke before it gave an answer.
    unevaluated: bool,
}

/// The record a predicate can read, and the name `it` goes by there.
#[derive(Clone, Copy)]
struct Around<'a> {
    shape: &'a Rc<Shape>,
    values: &'a [Value],
    field: &'a str,
}

type Issues = Vec<Issue>;

impl Machine {
    pub(crate) fn cast(&mut self, v: &Value, site: &CastSite) -> Result<Value> {
        if let (Type::Num, Value::Str(s)) = (&*site.ty, v) {
            if let Some(n) = parse_number(s.as_str()) {
                return Ok(Value::Num(n));
            }
        }
        let mut issues = vec![];
        let out = self.convert(Data::Value(v), &site.ty, &Path::Root, None, &mut issues);
        match out {
            Some(out) if issues.is_empty() => Ok(out),
            _ if site.optional => Ok(Value::Missing),
            _ => {
                let mut text = format!("{} does not fit {}", site.source, site.shown);
                for i in issues {
                    let path = if i.path.is_empty() { "$" } else { &i.path };
                    text.push_str(&format!("\n  {path}: {}", i.message));
                }
                let e = Error::new(text, 0);
                let sheet = [".csv\")", ".tsv\")"].iter().any(|end| site.source.ends_with(end));
                Err(if site.source.starts_with("read(") && sheet {
                    let path = &site.source["read(".len()..site.source.len() - 1];
                    e.hint(format!("use \"csv\", then csv.typed({path}, {{ph: \"num?\"}}) as {}", site.shown))
                } else {
                    e
                })
            }
        }
    }

    /// What a model read out of a picture, as the type it was asked for.
    pub(crate) fn fits(&mut self, v: &Value, ty: &Ty) -> Result<Value> {
        let mut issues = vec![];
        let out = self.convert(Data::Value(v), ty, &Path::Root, None, &mut issues);
        match out {
            Some(out) if issues.is_empty() => Ok(out),
            _ => {
                let line = |i: Issue| format!("\n  {}: {}", if i.path.is_empty() { "$" } else { &i.path }, i.message);
                let lines: String = issues.into_iter().map(line).collect();
                Err(Error::new(format!("the extraction does not fit the schema{lines}"), 0))
            }
        }
    }

    /// What an annotated `let` does to its value, or None to leave it.
    pub(crate) fn annotate(&mut self, v: &Value, site: &CastSite) -> Result<Option<Value>> {
        match v {
            Value::Json(_) => self.cast(v, site).map(Some),
            Value::Table(t) if t.borrow().cols.is_empty() => {
                // A row pushed later may carry more than the declared type,
                // and an empty table has nothing else to say which to keep.
                if let Type::Table(row) = &*site.ty {
                    if let Type::Record(r) = &*open(row) {
                        t.borrow_mut().shape = shape_of(r);
                    }
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// `let good, issues = data as T`. A list converts row by row and keeps
    /// the rows that fit.
    pub(crate) fn cast_pair(&mut self, v: &Value, site: &CastSite) -> Result<(Value, Value)> {
        let mut issues = vec![];
        let good = match &*site.ty {
            Type::List(elem) => Value::list(self.sift(v, elem, &mut issues)?),
            Type::Table(elem) => {
                let rows = rows(Data::Value(v)).map(Value::list);
                let good = self.sift(rows.as_ref().unwrap_or(v), elem, &mut issues)?;
                rows_to_table(&good, elem)
            }
            _ => {
                let out = self.convert(Data::Value(v), &site.ty, &Path::Root, None, &mut issues);
                Value::opt(out.filter(|_| issues.is_empty()))
            }
        };
        let shape = Shape::new(&["path", "message"]);
        let issue = |i: Issue| {
            let path = if i.path.is_empty() { "$".into() } else { i.path };
            Value::record(&shape, vec![Value::str(path), Value::str(i.message)])
        };
        Ok((good, Value::list(issues.into_iter().map(issue).collect())))
    }

    fn sift(&mut self, v: &Value, elem: &Ty, issues: &mut Issues) -> Result<Vec<Value>> {
        let mut good = vec![];
        let mut one = |m: &mut Machine, i: usize, row: Data| {
            let mut wrong = vec![];
            let out = m.convert(row, elem, &Path::Index(&Path::Root, i), None, &mut wrong);
            if let (Some(out), true) = (out, wrong.is_empty()) {
                good.push(out);
            }
            issues.extend(wrong);
        };
        match v {
            Value::List(l) => {
                let items = l.borrow().to_values();
                items.iter().enumerate().for_each(|(i, v)| one(self, i, Data::Value(v)));
            }
            Value::Json(j) if j.is_array() => {
                let items = j.as_array().map_or(&[][..], |a| a);
                items.iter().enumerate().for_each(|(i, v)| one(self, i, Data::Json(v)));
            }
            v => {
                let shown = self.shown(Data::Value(v));
                return Err(Error::new(format!("as each wants a list of rows, got {shown}"), 0));
            }
        }
        Ok(good)
    }

    fn shown(&mut self, v: Data) -> String {
        match v {
            Data::Value(Value::Json(j)) => self.pretty(&plain(j)),
            Data::Value(v) => self.pretty(v),
            Data::Json(j) => self.pretty(&plain(j)),
        }
    }

    /// A distribution whose every sample could be an `elem`. What it was made
    /// from says so where it can, since drawing would move the random stream.
    fn dist_of(&mut self, d: &Rc<Dist>, elem: &Ty, path: &Path, issues: &mut Issues) -> Option<Value> {
        use crate::value::Sampler::*;
        let samples = match &d.samples {
            DistSamples::Later(l) => match &l.sampler {
                Gauss(..) | Uniform(..) | LogNormal(..) | Count(_) | Family(..) => vec![Value::Num(0.0)],
                Joint(..) => vec![self.sample_values(d).swap_remove(0)],
                Bernoulli(_) => vec![Value::Bool(true)],
                Same(v) => vec![v.clone()],
                Choice(options) => options.clone(),
            },
            DistSamples::Num(_) if monty_check::algebra::numeric(elem) => vec![],
            DistSamples::Bool(_) => vec![Value::Bool(true)],
            DistSamples::Num(v) => v.iter().map(|n| Value::Num(*n)).collect(),
            DistSamples::Any(v) => v.to_vec(),
        };
        let mut misfits = vec![];
        let fits = samples.iter().all(|v| self.convert(Data::Value(v), elem, path, None, &mut misfits).is_some());
        if fits && misfits.is_empty() {
            return Some(Value::Dist(d.clone()));
        }
        let want = monty_check::algebra::pretty(elem, &|_| None);
        let got = self.dist_text(d);
        issues.push(path.issue(format!("wanted a distribution of {want}, got {got}")));
        None
    }

    /// The value as `t`, or None with the reasons added to `issues`.
    fn convert(
        &mut self,
        v: Data,
        t: &Ty,
        path: &Path,
        around: Option<Around>,
        issues: &mut Issues,
    ) -> Option<Value> {
        // Only a type that holds itself can follow a value round for ever.
        let (Type::Rec(..), Data::Value(held)) = (&**t, v) else {
            return self.convert_inside(v, t, path, around, issues);
        };
        let t = open(t);
        self.within(held, |m| m.convert_inside(v, &t, path, around, issues)).unwrap_or_else(|| {
            issues.push(path.issue("holds itself, so there is no end to converting it".into()));
            None
        })
    }

    fn convert_inside(
        &mut self,
        v: Data,
        t: &Ty,
        path: &Path,
        around: Option<Around>,
        issues: &mut Issues,
    ) -> Option<Value> {
        let v = match v {
            Data::Value(Value::Json(j)) => Data::Json(j),
            v => v,
        };
        let t = &open(t);
        let nothing = matches!(v, Data::Value(Value::Nil) | Data::Json(Json::Null));
        if let Type::Opt(inner) = &**t {
            if nothing || matches!(v, Data::Value(Value::Missing)) {
                return Some(Value::Missing);
            }
            return self.convert(v, inner, path, around, issues);
        }
        if nothing {
            issues.push(path.issue("missing".into()));
            return None;
        }
        if let Data::Value(held @ Value::Sym(_)) = v {
            if matches!(**t, Type::Num | Type::Quantity(_)) {
                return Some(held.clone());
            }
            crate::trace::spoil();
        }
        let message = match &**t {
            Type::Num | Type::Quantity(_) => match number(v) {
                Some(n) => return Some(Value::Num(n)),
                None => format!("wanted num, got {}", self.shown(v)),
            },
            Type::Dur => match (v, number(v)) {
                (Data::Value(Value::Dur(s)), _) => return Some(Value::Dur(*s)),
                (_, Some(n)) => return Some(Value::Dur(n)),
                _ => format!("wanted dur, got {}", self.shown(v)),
            },
            Type::Str => match v {
                Data::Value(Value::Str(s)) => return Some(Value::Str(s.clone())),
                Data::Json(Json::String(s)) => return Some(Value::str(s.as_str())),
                _ => format!("wanted str, got {}", self.shown(v)),
            },
            Type::Bool => match v {
                Data::Value(Value::Bool(b)) | Data::Json(Json::Bool(b)) => return Some(Value::Bool(*b)),
                _ => format!("wanted bool, got {}", self.shown(v)),
            },
            Type::Json => match v {
                Data::Json(j) => return Some(Value::Json(Rc::new(j.clone()))),
                Data::Value(v) => match self.json_of(v) {
                    Ok(j) => return Some(Value::Json(Rc::new(j))),
                    Err(e) => e.message,
                },
            },
            Type::Lit(l) if fits(v, l) => return Some(lit(l)),
            Type::Lit(l) => format!("{} is not {}", self.shown(v), literal(l)),
            Type::Union(ls) => match ls.iter().find(|l| fits(v, l)) {
                Some(l) => return Some(lit(l)),
                None => format!("{} is not {}", self.shown(v), union(ls)),
            },
            Type::Refined(r) => {
                let before = issues.len();
                let out = self.convert(v, &r.base, path, around, issues)?;
                if issues.len() == before {
                    self.constrain(&out, r, path, around, issues);
                }
                return Some(out);
            }
            Type::List(elem) => {
                if let (Data::Value(Value::List(l)), Type::Num) = (v, &**elem) {
                    if let List::Nums(v) = &*l.borrow() {
                        return Some(Value::nums(v.clone()));
                    }
                }
                return self.items(v, elem, path, around, issues).map(Value::list);
            }
            Type::Col(elem) => {
                let mut list = None;
                if let Data::Value(Value::Col(c)) = v {
                    if matches!((&**c, &**elem), (Col::Num(_), Type::Num)) {
                        return Some(Value::Col(c.clone()));
                    }
                    list = Some(Value::list(c.iter().collect()));
                }
                let v = list.as_ref().map_or(v, Data::Value);
                let out = self.items(v, elem, path, around, issues)?;
                return Some(Value::Col(Rc::new(Col::from(out))));
            }
            Type::Dist(elem) => match v {
                Data::Value(Value::Dist(d)) => return self.dist_of(d, elem, path, issues),
                Data::Value(Value::Num(n)) if monty_check::algebra::numeric(elem) => return Some(Value::Num(*n)),
                _ => format!("wanted a distribution, got {}", self.shown(v)),
            },
            Type::Table(elem) => match rows(v).map(Value::list) {
                None => "wanted a list of rows, or an object of columns of one length".into(),
                Some(list) => {
                    let before = issues.len();
                    let out = self.items(Data::Value(&list), elem, path, around, issues)?;
                    return (issues.len() == before).then(|| rows_to_table(&out, elem));
                }
            },
            Type::Map(key, value) => return self.object(v, key, value, path, issues),
            Type::Record(r) => return self.record(v, r, path, issues),
            _ => format!("cannot convert into {}", monty_check::algebra::pretty(t, &|_| None)),
        };
        issues.push(path.issue(message));
        None
    }

    fn items(
        &mut self,
        v: Data,
        elem: &Ty,
        path: &Path,
        around: Option<Around>,
        issues: &mut Issues,
    ) -> Option<Vec<Value>> {
        let mut out = vec![];
        let mut one = |m: &mut Machine, i: usize, v: Data, issues: &mut Issues| {
            out.push(m.convert(v, elem, &Path::Index(path, i), around, issues).unwrap_or(Value::Missing));
        };
        match v {
            Data::Value(Value::List(l)) => {
                let items = l.borrow().to_values();
                items.iter().enumerate().for_each(|(i, v)| one(self, i, Data::Value(v), issues));
            }
            Data::Json(Json::Array(a)) => a.iter().enumerate().for_each(|(i, v)| one(self, i, Data::Json(v), issues)),
            v => {
                issues.push(path.issue(format!("wanted a list, got {}", self.shown(v))));
                return None;
            }
        }
        Some(out)
    }

    /// An object whose keys are data, where a record's are known ahead.
    fn object(&mut self, v: Data, key: &Ty, value: &Ty, path: &Path, issues: &mut Issues) -> Option<Value> {
        let entries: Vec<(Value, Value)> = match v {
            Data::Json(Json::Object(o)) => {
                o.iter().map(|(k, v)| (Value::str(k.as_str()), Value::Json(Rc::new(v.clone())))).collect()
            }
            Data::Value(Value::Map(m)) => m.borrow().iter().map(|(k, v)| (k.0.clone(), v.clone())).collect(),
            Data::Value(Value::Record(r)) => {
                let values = r.values.borrow();
                r.shape.names.iter().zip(values.iter()).map(|(k, v)| (Value::str(&**k), v.clone())).collect()
            }
            v => {
                issues.push(path.issue(format!("wanted an object, got {}", self.shown(v))));
                return None;
            }
        };
        let mut out = Map::default();
        for (k, v) in entries {
            let name = match &k {
                Value::Str(s) => s.as_str().to_string(),
                k => self.pretty(k),
            };
            let at = Path::Field(path, &name);
            let k = self.convert(Data::Value(&k), key, &at, None, issues);
            let v = self.convert(Data::Value(&v), value, &at, None, issues);
            if let (Some(Ok(k)), Some(v)) = (k.map(Key::new), v) {
                out.insert(k, v);
            }
        }
        Some(Value::Map(Rc::new(RefCell::new(out))))
    }

    /// Each field first, then each field's constraint, because a constraint
    /// may read a sibling.
    fn record(&mut self, v: Data, t: &RecordType, path: &Path, issues: &mut Issues) -> Option<Value> {
        if !matches!(v, Data::Value(Value::Record(_)) | Data::Json(Json::Object(_))) {
            issues.push(path.issue(format!("wanted a record, got {}", self.shown(v))));
            return None;
        }
        let start = issues.len();
        let shape = shape_of(t);
        let mut out = Vec::with_capacity(t.fields.len());
        let mut sound = Vec::with_capacity(t.fields.len());
        for f in &t.fields {
            let held;
            let given = match v {
                Data::Value(Value::Record(r)) => {
                    held = r.get(&f.name);
                    held.as_ref().map(Data::Value)
                }
                Data::Json(Json::Object(o)) => o.get(&*f.name).map(Data::Json),
                _ => None,
            };
            let given = given.filter(|v| !matches!(v, Data::Value(Value::Nil | Value::Missing) | Data::Json(Json::Null)));
            let at = Path::Field(path, &f.name);
            let before = issues.len();
            let got = match (given, &f.default, &*open(&f.ty)) {
                (Some(v), _, Type::Refined(r)) => self.convert(v, &r.base, &at, None, issues),
                (Some(v), ..) => self.convert(v, &f.ty, &at, None, issues),
                (None, Some(d), _) => Some(lit(d)),
                (None, None, Type::Opt(_)) => Some(Value::Missing),
                _ => {
                    issues.push(at.issue("missing".into()));
                    None
                }
            };
            sound.push(issues.len() == before);
            out.push(got.unwrap_or(Value::Missing));
        }
        let broken = issues.len() > start;
        let mut later = vec![];
        for (i, f) in t.fields.iter().enumerate() {
            if let (Type::Refined(_), true) = (&*open(&f.ty), sound[i]) {
                let around = Around { shape: &shape, values: &out, field: &f.name };
                self.convert(Data::Value(&out[i]), &f.ty, &Path::Field(path, &f.name), Some(around), &mut later);
            }
        }
        // With a sibling already broken, a constraint nobody could evaluate
        // is a consequence of that and no second finding.
        issues.extend(later.into_iter().filter(|i| !(broken && i.unevaluated)));
        Some(Value::record(&shape, out))
    }

    fn constrain(&mut self, v: &Value, r: &Refinement, path: &Path, around: Option<Around>, issues: &mut Issues) {
        let label = monty_check::pred::label(r, around.map(|a| a.field));
        let (message, unevaluated) = match self.holds(v, r, around) {
            Ok(Value::Bool(true)) => return,
            Ok(_) => (format!("{} fails {label}", self.pretty(v)), false),
            Err(e) => (format!("constraint {label} could not be evaluated ({})", e.message), true),
        };
        issues.push(Issue { path: path.text(), message, unevaluated });
    }

    fn holds(&mut self, v: &Value, r: &Refinement, around: Option<Around>) -> Result<Value> {
        let shape = around.map_or(0, |a| Rc::as_ptr(a.shape) as usize);
        let key = (Rc::as_ptr(&r.pred) as usize, shape);
        let proto = match self.predicates.seen.get(&key) {
            Some((proto, _)) => proto.clone(),
            None => {
                let mut names: Vec<Rc<str>> = vec!["it".into()];
                names.extend(around.iter().flat_map(|a| a.shape.names.iter().cloned()));
                let globals = self.predicates.globals.clone();
                let proto = predicate(&r.pred, &names, &globals, self)?;
                self.predicates.seen.insert(key, (proto.clone(), r.pred.clone()));
                proto
            }
        };
        let mut args = vec![v.clone()];
        args.extend(around.iter().flat_map(|a| a.values.iter().cloned()));
        self.call_value(&Value::Fn(Closure::plain(proto)), &args)
    }
}

fn number(v: Data) -> Option<f64> {
    match v {
        Data::Value(Value::Num(n)) => Some(*n),
        Data::Json(Json::Number(n)) => n.as_f64(),
        _ => None,
    }
}

fn fits(v: Data, l: &Lit) -> bool {
    match (v, l) {
        (Data::Value(Value::Num(n)), Lit::Dur(m)) => n == m,
        (Data::Value(v), l) => eq(v, &lit(l)),
        (Data::Json(Json::Number(n)), Lit::Num(m) | Lit::Dur(m)) => n.as_f64() == Some(*m),
        (Data::Json(Json::String(s)), Lit::Str(t)) => s == t,
        (Data::Json(Json::Bool(a)), Lit::Bool(b)) => a == b,
        _ => false,
    }
}

fn shape_of(t: &RecordType) -> Rc<Shape> {
    let names: Vec<&str> = t.fields.iter().map(|f| &*f.name).collect();
    Shape::new(&names)
}

/// The rows of a table however it was written down, or None.
fn rows(v: Data) -> Option<Vec<Value>> {
    match v {
        Data::Value(Value::Json(j)) => rows(Data::Json(j)),
        Data::Value(Value::Table(t)) => {
            let t = t.borrow();
            Some((0..t.len()).map(|i| t.row(i)).collect())
        }
        Data::Value(Value::List(l)) => Some(l.borrow().to_values()),
        Data::Value(Value::Record(r)) => {
            let values = r.values.borrow();
            across(&r.shape, values.iter().map(|v| v.to_values().ok()).collect::<Option<_>>()?)
        }
        Data::Json(Json::Array(a)) => Some(a.iter().map(|v| Value::Json(Rc::new(v.clone()))).collect()),
        Data::Json(Json::Object(o)) => {
            let names: Vec<&String> = o.keys().collect();
            let col = |v: &Json| Some(v.as_array()?.iter().map(|v| Value::Json(Rc::new(v.clone()))).collect());
            across(&Shape::new(&names), o.values().map(col).collect::<Option<_>>()?)
        }
        _ => None,
    }
}

fn across(shape: &Rc<Shape>, cols: Vec<Vec<Value>>) -> Option<Vec<Value>> {
    let n = cols.first()?.len();
    let row = |i: usize| Value::record(shape, cols.iter().map(|c| c[i].clone()).collect());
    cols.iter().all(|c| c.len() == n).then(|| (0..n).map(row).collect())
}

fn rows_to_table(rows: &[Value], elem: &Ty) -> Value {
    let shape = match &*open(elem) {
        Type::Record(r) => shape_of(r),
        _ => Shape::new::<&str>(&[]),
    };
    let mut cols = vec![];
    if !rows.is_empty() {
        let column = |i: usize| {
            let cell = |row: &Value| match row {
                Value::Record(r) => r.values.borrow().get(i).cloned().unwrap_or(Value::Missing),
                _ => Value::Missing,
            };
            Col::from(rows.iter().map(cell).collect::<Vec<_>>())
        };
        cols = (0..shape.names.len()).map(column).collect();
    }
    table(Table { shape, cols })
}

/// A number the way a person types one: spaces round it, and an underscore
/// between two digits.
pub fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim();
    let b = s.as_bytes();
    let digit = |i: Option<usize>| i.and_then(|i| b.get(i)).is_some_and(u8::is_ascii_digit);
    if s.char_indices().any(|(i, c)| c == '_' && !(digit(i.checked_sub(1)) && digit(Some(i + 1)))) {
        return None;
    }
    s.replace('_', "").parse().ok()
}
