//! The methods of the core types.

use crate::average;
use crate::builtins::data;
use crate::code::CallSite;
use crate::machine::{put_column, row_values, table, Args, Machine};
use crate::media::is_media;
use crate::ops::{eq, order};
use crate::service::Service;
use crate::stream::Stream;
use crate::text::sum;
use crate::trace::untraceable;
use crate::value::{Col, Key, List, Map, Set, Shape, Str, Table};
use crate::{sym, Error, Result, Value};
use fancy_regex::Regex;
use monty_syntax::ast::BinOp;
use indexmap::IndexMap;
use rustc_hash::{FxBuildHasher, FxHashMap};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

/// The bytes a string may be asked to grow to.
const LONGEST: usize = 1 << if cfg!(target_arch = "wasm32") { 28 } else { 32 };

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// Whether a function being recorded put a number of its own in here.
fn traced(items: &[Value]) -> bool {
    items.iter().any(|v| matches!(v, Value::Sym(_)))
}

pub fn truth(v: Value) -> Result<bool> {
    match v {
        Value::Bool(b) => Ok(b),
        _ => err("condition must be a bool"),
    }
}

/// A whole number, 0 or more.
pub fn whole(m: &mut Machine, v: &Value, what: &str) -> Result<usize> {
    match v {
        Value::Num(n) if n.fract() == 0.0 && *n >= 0.0 && *n < 9e15 => Ok(*n as usize),
        v => {
            let shown = m.pretty(v);
            err(format!("{what}, got {shown}"))
        }
    }
}

/// A count with no meaning at zero.
fn run_size(m: &mut Machine, v: &Value, name: &str, what: &str) -> Result<usize> {
    match whole(m, v, &format!("{name} wants a whole {what}"))? {
        0 => err(format!("{name} wants a {what} of at least 1")),
        n => Ok(n),
    }
}

fn regex(pattern: &str) -> Result<Rc<Regex>> {
    thread_local! {
        static SEEN: RefCell<FxHashMap<String, Rc<Regex>>> = RefCell::default();
    }
    SEEN.with(|seen| {
        if let Some(r) = seen.borrow().get(pattern) {
            return Ok(r.clone());
        }
        let made = Regex::new(pattern).map_err(|e| Error::new(format!("bad pattern: {e}"), 0))?;
        let made = Rc::new(made);
        let mut seen = seen.borrow_mut();
        // A program that builds patterns from data would fill memory.
        if seen.len() >= 256 {
            seen.clear();
        }
        seen.insert(pattern.into(), made.clone());
        Ok(made)
    })
}

fn tangled(e: fancy_regex::Error) -> Error {
    Error::new(format!("the pattern gave up: {e}"), 0)
}

/// Lines without their breaks, on every break Unicode knows.
fn lines(s: &str) -> Vec<Value> {
    let brk =
        |c: char| matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let mut out = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        let Some(at) = rest.find(brk) else {
            out.push(Value::str(rest));
            break;
        };
        out.push(Value::str(&rest[..at]));
        let after = &rest[at..];
        let len = if after.starts_with("\r\n") { 2 } else { after.chars().next().map_or(1, char::len_utf8) };
        rest = &after[len..];
    }
    out
}

fn title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = c.is_whitespace();
    }
    out
}

fn option<'a>(named: &'a [(Rc<str>, Value)], name: &str) -> Option<&'a Value> {
    named.iter().find(|(k, _)| &**k == name).map(|(_, v)| v)
}

impl Machine {
    pub(crate) fn averaged(&mut self, v: &Value, name: u16) -> Result<Value> {
        let (word, least, f): (_, _, fn(&[f64]) -> f64) = match name {
            sym::MEAN => ("mean", 1, average::mean),
            sym::SD => ("sd", 2, average::sd),
            _ => ("median", 1, average::median),
        };
        let items = match v {
            Value::List(l) => match &*l.borrow() {
                List::Any(v) if traced(v) => v.clone(),
                _ => vec![],
            },
            Value::Col(c) => match &**c {
                Col::Any(v) if traced(v) => v.to_vec(),
                _ => vec![],
            },
            _ => vec![],
        };
        if name == sym::MEAN && !items.is_empty() {
            let total = self.trace_sum(&items)?;
            return self.plain(BinOp::Div, &total, &Value::Num(items.len() as f64));
        }
        Ok(Value::Num(f(&data(v, word, least)?.unwrap_or_default())))
    }

    pub(crate) fn method(
        &mut self,
        target: Value,
        name: u16,
        mut args: Args,
        named: Vec<(Rc<str>, Value)>,
    ) -> Result<Value> {
        let found = match &target {
            Value::Str(s) => self.str_method(s, name, &args)?,
            Value::List(l) => self.list_method(l, name, &args, &named)?,
            Value::Map(m) => self.map_method(m, name, &args)?,
            Value::Set(s) => self.set_method(s, name, &args)?,
            Value::Table(t) => self.table_method(t, name, &args, &named)?,
            Value::Col(c) => self.column_method(c, name, &args)?,
            Value::Dist(_) | Value::Num(_) | Value::Bool(_) => self.dist_method(&target, name, &args, &named)?,
            Value::Json(_) => self.json_method(&target, name, &args)?,
            Value::Object(o) => {
                if o.as_any().is::<Stream>() {
                    self.stream_method(&target, name, &args)?
                } else if let Some(s) = o.as_any().downcast_ref::<Service>() {
                    let positional = args.len();
                    let (names, values): (Vec<_>, Vec<_>) = named.into_iter().unzip();
                    args.extend(values);
                    let site = CallSite { positional, names, name, piped: false };
                    return self.reach(s, &sym::name(name), args, Some(&site));
                } else {
                    if is_media(&target) {
                        if let Some(v) = self.media_method(&target, &sym::name(name), &args, &named)? {
                            return Ok(v);
                        }
                    }
                    args.extend(named.into_iter().map(|(_, v)| v));
                    return o.clone().method(self, &sym::name(name), &args);
                }
            }
            _ => None,
        };
        match found {
            Some(v) => Ok(v),
            None => {
                let shown = self.pretty(&target);
                err(format!("{shown} has no method '{}'", sym::name(name)))
            }
        }
    }

    fn str_method(&mut self, s: &Rc<Str>, name: u16, args: &[Value]) -> Result<Option<Value>> {
        let t = s.as_str();
        Ok(Some(match (name, args) {
            (sym::LOWER, []) => Value::str(t.to_lowercase()),
            (sym::UPPER, []) => Value::str(t.to_uppercase()),
            (sym::TRIM, []) => Value::str(t.trim()),
            (sym::TRIM_START, []) => Value::str(t.trim_start()),
            (sym::TRIM_END, []) => Value::str(t.trim_end()),
            (sym::LINES, []) => Value::list(lines(t)),
            (sym::WORDS, []) => Value::list(t.split_whitespace().map(Value::str).collect()),
            (sym::CHARS, []) => Value::list(t.chars().map(|c| self.letter(c)).collect()),
            (sym::REVERSE, []) => Value::str(t.chars().rev().collect::<String>()),
            (sym::TITLE, []) => Value::str(title(t)),
            (sym::SPLIT, [sep]) => match sep {
                Value::Str(sep) if !sep.is_empty() => Value::list(t.split(sep.as_str()).map(Value::str).collect()),
                _ => return err("split wants a non-empty separator string"),
            },
            (sym::REPLACE, [from, to]) => Value::str(t.replace(from.as_str()?, to.as_str()?)),
            (sym::STARTS_WITH, [p]) => Value::Bool(t.starts_with(p.as_str()?)),
            (sym::ENDS_WITH, [p]) => Value::Bool(t.ends_with(p.as_str()?)),
            (sym::CONTAINS, [p]) => Value::Bool(t.contains(p.as_str()?)),
            (sym::INDEX_OF, [p]) => {
                let chars = |at: usize| if s.is_ascii() { at } else { t[..at].chars().count() };
                Value::opt(t.find(p.as_str()?).map(|at| Value::Num(chars(at) as f64)))
            }
            (sym::COUNT, [p]) => match p {
                Value::Str(p) if !p.is_empty() => Value::Num(t.matches(p.as_str()).count() as f64),
                _ => return err("count wants a non-empty string to look for"),
            },
            (sym::REPEAT, [n]) => {
                let n = whole(self, n, "repeat wants a whole number of copies")?;
                if t.len().saturating_mul(n) > LONGEST {
                    return err(format!("{n} copies of that string do not fit in memory"));
                }
                Value::str(t.repeat(n))
            }
            (sym::PAD_START | sym::PAD_END, [width, rest @ ..]) if rest.len() < 2 => {
                let who = sym::name(name);
                let width = whole(self, width, &format!("{who} wants a whole width"))?;
                let fill = match rest.first() {
                    None => " ",
                    Some(Value::Str(f)) if f.len() == 1 => f.as_str(),
                    Some(v) => {
                        let shown = self.pretty(v);
                        return err(format!("{who} wants a single fill character, got {shown}"));
                    }
                };
                let short = width.saturating_sub(s.len());
                if short.saturating_mul(fill.len()) > LONGEST {
                    return err(format!("a string {width} wide does not fit in memory"));
                }
                let pad = fill.repeat(short);
                Value::str(if name == sym::PAD_START { pad + t } else { t.to_string() + &pad })
            }
            (sym::MATCHES, [p]) => Value::Bool(regex(p.as_str()?)?.is_match(t).map_err(tangled)?),
            (sym::SEARCH, [p]) => {
                Value::opt(regex(p.as_str()?)?.find(t).map_err(tangled)?.map(|m| Value::str(m.as_str())))
            }
            (sym::FIND_ALL, [p]) => {
                let r = regex(p.as_str()?)?;
                let all = r.find_iter(t).map(|m| m.map(|m| Value::str(m.as_str())).map_err(tangled));
                Value::list(all.collect::<Result<_>>()?)
            }
            (sym::COUNT_MATCHES, [p]) => {
                let r = regex(p.as_str()?)?;
                let hits = r.find_iter(t).map(|m| m.map_err(tangled)).collect::<Result<Vec<_>>>()?;
                Value::Num(hits.len() as f64)
            }
            _ => return Ok(None),
        }))
    }

    fn changes(&mut self, v: &Value) {
        if self.tracing.is_some() {
            self.trace_change(v);
        }
    }

    fn test_with(&mut self, f: &Value, v: &Value) -> Result<bool> {
        let v = self.call_value(f, std::slice::from_ref(v))?;
        self.truthy(&v)
    }

    /// The spots a test keeps, of the first `len`. They are read as the walk
    /// goes, and the function may push more behind them.
    fn kept(&mut self, f: &Value, len: usize, at: &dyn Fn(usize) -> Option<Value>) -> Result<Vec<usize>> {
        let mut out = vec![];
        for i in 0..len {
            let Some(v) = at(i) else { break };
            if self.test_with(f, &v)? {
                out.push(i);
            }
        }
        Ok(out)
    }

    fn mapped(&mut self, f: &Value, len: usize, at: &dyn Fn(usize) -> Option<Value>) -> Result<Vec<Value>> {
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let Some(v) = at(i) else { break };
            out.push(self.call_value(f, std::slice::from_ref(&v))?);
        }
        Ok(out)
    }

    /// The spots of the elements under each key, in the order the keys appear.
    fn grouped(
        &mut self,
        f: &Value,
        len: usize,
        at: &dyn Fn(usize) -> Option<Value>,
    ) -> Result<IndexMap<Key, Vec<usize>, FxBuildHasher>> {
        let mut groups: IndexMap<Key, Vec<usize>, FxBuildHasher> = Default::default();
        for (i, k) in self.mapped(f, len, at)?.iter().enumerate() {
            groups.entry(self.key(k)?).or_default().push(i);
        }
        Ok(groups)
    }

    /// Where the smallest or largest of some keys is, the first of an equal
    /// run. A key that is not a number is both, so that the answer does not
    /// depend on the order and a bad value is not lost.
    fn extreme(&mut self, keys: &[Value], least: bool) -> Result<Option<usize>> {
        let wanted = if least { Ordering::Less } else { Ordering::Greater };
        if traced(keys) {
            return untraceable();
        }
        if let Some(i) = keys.iter().position(|k| matches!(k, Value::Num(n) | Value::Dur(n) if n.is_nan())) {
            return Ok(Some(i));
        }
        let mut best = 0;
        for (i, k) in keys.iter().enumerate().skip(1) {
            match order(k, &keys[best]) {
                Some(o) if o == wanted => best = i,
                Some(_) => {}
                None => {
                    let (a, b) = (self.pretty(&keys[best]), self.pretty(k));
                    return err(format!("cannot compare {a} and {b}"));
                }
            }
        }
        Ok((!keys.is_empty()).then_some(best))
    }

    pub(crate) fn extreme_of(&mut self, items: &[Value], least: bool) -> Result<Value> {
        if traced(items) {
            return self.trace_extreme(items, least);
        }
        let at = self.extreme(items, least)?;
        Ok(Value::opt(at.map(|i| items[i].clone())))
    }

    fn list_method(
        &mut self,
        l: &Rc<RefCell<List>>,
        name: u16,
        args: &[Value],
        named: &[(Rc<str>, Value)],
    ) -> Result<Option<Value>> {
        let at = |i: usize| l.borrow().get(i);
        let part = |a: usize, b: usize| match &*l.borrow() {
            List::Nums(v) => Value::nums(v[a..b].to_vec()),
            List::Any(v) => Value::list(v[a..b].to_vec()),
        };
        let pick = |spots: &[usize]| match &*l.borrow() {
            List::Nums(v) => Value::nums(spots.iter().filter_map(|i| v.get(*i).copied()).collect()),
            List::Any(v) => Value::list(spots.iter().filter_map(|i| v.get(*i).cloned()).collect()),
        };
        let len = l.borrow().len();
        let items = (0..len).map_while(at);
        Ok(Some(match (name, args) {
            (sym::PUSH, [v]) => {
                self.changes(&Value::List(l.clone()));
                l.borrow_mut().push(v.clone());
                Value::Nil
            }
            (sym::MAP, [f]) => Value::list(self.mapped(f, len, &at)?),
            (sym::FILTER, [f]) => {
                let mut out = vec![];
                for v in items {
                    if self.test_with(f, &v)? {
                        out.push(v);
                    }
                }
                Value::list(out)
            }
            (sym::REDUCE, [f, start]) => {
                let mut acc = start.clone();
                for v in items {
                    acc = self.call_value(f, &[acc, v])?;
                }
                acc
            }
            (sym::SCAN, [f, start]) => {
                let mut acc = start.clone();
                let mut out = Vec::with_capacity(len);
                for v in items {
                    acc = self.call_value(f, &[acc, v])?;
                    out.push(acc.clone());
                }
                Value::list(out)
            }
            (sym::CUMSUM, []) => {
                let xs = data(&Value::List(l.clone()), "cumsum", 0)?.unwrap_or_default();
                Value::nums(average::running(&xs))
            }
            (sym::JOIN, [sep]) => {
                let sep = sep.as_str()?;
                let mut out = String::new();
                for i in 0..len {
                    let v = at(i).unwrap_or(Value::Nil);
                    let Value::Str(s) = &v else {
                        let shown = self.pretty(&v);
                        return err(format!("join wants a list of strings, and found {shown} at {i}"));
                    };
                    if i > 0 {
                        out.push_str(sep);
                    }
                    out.push_str(s.as_str());
                }
                Value::str(out)
            }
            (sym::STREAM, []) => {
                let (items, mut at) = (l.clone(), 0);
                Value::object(Stream::new("list", move |_| {
                    at += 1;
                    Ok(items.borrow().get(at - 1))
                }))
            }
            (sym::TALLY, []) => {
                let mut counts: IndexMap<Key, f64, FxBuildHasher> = Default::default();
                for v in l.borrow().to_values() {
                    match Key::new(v.clone()) {
                        Ok(k) => *counts.entry(k).or_default() += 1.0,
                        Err(_) => {
                            let shown = self.pretty(&v);
                            return err(format!("tally cannot count {shown}"));
                        }
                    }
                }
                let mut counts: Vec<_> = counts.into_iter().collect();
                counts.sort_by(|a, b| b.1.total_cmp(&a.1));
                let shape = Shape::new(&["value", "count"]);
                let row = |(k, n): (Key, f64)| Value::record(&shape, vec![k.0, Value::Num(n)]);
                Value::list(counts.into_iter().map(row).collect())
            }
            (sym::SORT, []) => {
                let desc = matches!(option(named, "desc"), Some(Value::Bool(true)));
                let keys = match option(named, "by") {
                    Some(by) => self.mapped(by, len, &at)?,
                    None => l.borrow().to_values(),
                };
                pick(&self.sorted(&keys, desc)?)
            }
            (sym::REVERSE, []) => pick(&(0..len).rev().collect::<Vec<_>>()),
            (sym::CONTAINS, [v]) => Value::Bool((0..len).any(|i| at(i).is_some_and(|x| eq(&x, v)))),
            (sym::INDEX_OF, [v]) => {
                let found = (0..len).find(|i| at(*i).is_some_and(|x| eq(&x, v)));
                Value::opt(found.map(|i| Value::Num(i as f64)))
            }
            (sym::FIRST, []) => Value::opt(at(0)),
            (sym::LAST, []) => Value::opt(len.checked_sub(1).and_then(at)),
            (sym::FIND | sym::ANY | sym::ALL, [f]) => {
                for v in items {
                    let hit = self.test_with(f, &v)?;
                    match name {
                        sym::FIND if hit => return Ok(Some(v)),
                        sym::ANY if hit => return Ok(Some(Value::Bool(true))),
                        sym::ALL if !hit => return Ok(Some(Value::Bool(false))),
                        _ => {}
                    }
                }
                if name == sym::FIND { Value::Missing } else { Value::Bool(name == sym::ALL) }
            }
            (sym::COUNT, [f]) => Value::Num(self.kept(f, len, &at)?.len() as f64),
            (sym::UNIQUE, []) => {
                let keys = match option(named, "by") {
                    Some(by) => self.mapped(by, len, &at)?,
                    None => l.borrow().to_values(),
                };
                let mut seen = Set::default();
                // What cannot be hashed, compared one by one.
                let mut others: Vec<Value> = vec![];
                let mut spots = vec![];
                for (i, k) in keys.into_iter().enumerate() {
                    let fresh = match Key::new(k.clone()) {
                        Ok(key) => seen.insert(key),
                        Err(_) => {
                            let fresh = !others.iter().any(|o| eq(o, &k));
                            if fresh {
                                others.push(k);
                            }
                            fresh
                        }
                    };
                    if fresh {
                        spots.push(i);
                    }
                }
                pick(&spots)
            }
            (sym::COMPACT, []) => {
                let items = l.borrow().to_values().into_iter();
                Value::list(items.filter(|v| !matches!(v, Value::Missing)).collect())
            }
            (sym::FLATTEN, []) => {
                let mut out = vec![];
                for v in l.borrow().to_values() {
                    match &v {
                        Value::List(inner) => out.extend(inner.borrow().to_values()),
                        v => {
                            let shown = self.pretty(v);
                            return err(format!("flatten wants a list of lists, and found {shown}"));
                        }
                    }
                }
                Value::list(out)
            }
            (sym::FLAT_MAP, [f]) => {
                let mut out = vec![];
                for v in items {
                    match self.call_value(f, &[v])? {
                        Value::List(piece) => out.extend(piece.borrow().to_values()),
                        v => {
                            let shown = self.pretty(&v);
                            return err(format!("flat_map wants a function returning a list, got {shown}"));
                        }
                    }
                }
                Value::list(out)
            }
            (sym::CHUNK, [n]) => {
                let size = run_size(self, n, "chunk", "size")?;
                Value::list((0..len).step_by(size).map(|a| part(a, (a + size).min(len))).collect())
            }
            (sym::CHUNK, []) if option(named, "by").is_some() => {
                let keys = self.mapped(option(named, "by").unwrap_or(&Value::Nil), len, &at)?;
                let (mut out, mut start) = (vec![], 0);
                for i in 1..=keys.len() {
                    if i == keys.len() || !eq(&keys[i], &keys[i - 1]) {
                        out.push(part(start, i));
                        start = i;
                    }
                }
                Value::list(out)
            }
            (sym::WINDOWS, [n]) => {
                let size = run_size(self, n, "windows", "size")?;
                Value::list((size..=len).map(|end| part(end - size, end)).collect())
            }
            (sym::PAIRS, []) => Value::list((2..=len).map(|end| part(end - 2, end)).collect()),
            (sym::STRIDE, [n]) => {
                let step = run_size(self, n, "stride", "step")?;
                pick(&(0..len).step_by(step).collect::<Vec<_>>())
            }
            (sym::TAKE, [n]) => part(0, whole(self, n, "take wants a whole count")?.min(len)),
            (sym::DROP, [n]) => part(whole(self, n, "drop wants a whole count")?.min(len), len),
            (sym::SUM, []) => match &*l.borrow() {
                List::Nums(v) => Value::Num(sum(v.iter().copied())),
                List::Any(v) if traced(v) => self.trace_sum(v)?,
                List::Any(v) => Value::Num(sum(v.iter().map(Value::as_num).collect::<Result<Vec<_>>>()?)),
            },
            (sym::SUM_BY, [f]) => {
                let keys = self.mapped(f, len, &at)?;
                if traced(&keys) {
                    return self.trace_sum(&keys).map(Some);
                }
                Value::Num(sum(keys.iter().map(Value::as_num).collect::<Result<Vec<_>>>()?))
            }
            (sym::MIN | sym::MAX, []) => {
                let items = l.borrow().to_values();
                self.extreme_of(&items, name == sym::MIN)?
            }
            (sym::MIN_BY | sym::MAX_BY, [f]) => {
                let keys = self.mapped(f, len, &at)?;
                Value::opt(self.extreme(&keys, name == sym::MIN_BY)?.and_then(at))
            }
            (sym::MEAN | sym::SD | sym::MEDIAN, []) => self.averaged(&Value::List(l.clone()), name)?,
            (sym::ZIP, [Value::List(other)]) => {
                let others = other.borrow().to_values();
                if others.len() != len {
                    return err(format!("zip wants two lists of one length, got {len} and {}", others.len()));
                }
                let mine = l.borrow().to_values();
                Value::list(mine.into_iter().zip(others).map(|(a, b)| Value::Tuple(Rc::new(vec![a, b]))).collect())
            }
            (sym::ENUMERATE, []) => {
                let shape = Shape::new(&["at", "value"]);
                let mine = l.borrow().to_values().into_iter().enumerate();
                Value::list(mine.map(|(i, v)| Value::record(&shape, vec![Value::Num(i as f64), v])).collect())
            }
            (sym::GROUP_BY, [f]) => {
                let groups = self.grouped(f, len, &at)?;
                let groups: Map = groups.into_iter().map(|(k, spots)| (k, pick(&spots))).collect();
                Value::Map(Rc::new(RefCell::new(groups)))
            }
            (sym::SHUFFLE, []) => {
                let mut spots: Vec<usize> = (0..len).collect();
                for i in (1..len).rev() {
                    spots.swap(i, self.rng.below(i + 1));
                }
                pick(&spots)
            }
            _ => return Ok(None),
        }))
    }

    fn map_method(&mut self, m: &Rc<RefCell<Map>>, name: u16, args: &[Value]) -> Result<Option<Value>> {
        Ok(Some(match (name, args) {
            (sym::GET, [k]) => {
                let k = self.key(k)?;
                Value::opt(m.borrow().get(&k).cloned())
            }
            (sym::HAS, [k]) => {
                let k = self.key(k)?;
                Value::Bool(m.borrow().contains_key(&k))
            }
            (sym::REMOVE, [k]) => {
                self.changes(&Value::Map(m.clone()));
                let k = self.key(k)?;
                let gone = m.borrow_mut().shift_remove(&k);
                Value::Bool(gone.is_some())
            }
            (sym::KEYS, []) => Value::list(m.borrow().keys().map(|k| k.0.clone()).collect()),
            (sym::VALUES, []) => Value::list(m.borrow().values().cloned().collect()),
            (sym::ITEMS, []) => {
                let pair = |(k, v): (&Key, &Value)| Value::Tuple(Rc::new(vec![k.0.clone(), v.clone()]));
                Value::list(m.borrow().iter().map(pair).collect())
            }
            _ => return Ok(None),
        }))
    }

    fn set_method(&mut self, s: &Rc<RefCell<Set>>, name: u16, args: &[Value]) -> Result<Option<Value>> {
        Ok(Some(match (name, args) {
            (sym::ADD | sym::REMOVE, [_]) if self.tracing.is_some() => return untraceable(),
            (sym::ADD, [v]) => Value::Bool(s.borrow_mut().insert(self.key(v)?)),
            (sym::HAS, [v]) => Value::Bool(s.borrow().contains(&self.key(v)?)),
            (sym::REMOVE, [v]) => Value::Bool(s.borrow_mut().shift_remove(&self.key(v)?)),
            (sym::UNION | sym::INTERSECT | sym::DIFFERENCE, [Value::Set(other)]) => {
                let (mine, other) = (s.borrow(), other.borrow());
                let out: Set = match name {
                    sym::UNION => mine.iter().chain(other.iter()).cloned().collect(),
                    sym::INTERSECT => mine.iter().filter(|k| other.contains(*k)).cloned().collect(),
                    _ => mine.iter().filter(|k| !other.contains(*k)).cloned().collect(),
                };
                Value::Set(Rc::new(RefCell::new(out)))
            }
            (sym::ITEMS, []) => Value::list(s.borrow().iter().map(|k| k.0.clone()).collect()),
            _ => return Ok(None),
        }))
    }

    /// Every pair of rows with one key, in the order of the left table and then
    /// of the right.
    fn joined(&mut self, left: &Table, right: &Table, on: &str, keep: bool) -> Result<Value> {
        // A table nothing was put in names its columns before it has any, and
        // may not know even their names.
        let filled = |t: &Table| match t.cols.is_empty() {
            true => Table { shape: t.shape.clone(), cols: t.shape.names.iter().map(|_| Col::from(vec![])).collect() },
            false => t.each_col(Col::clone),
        };
        let (left, right) = (&filled(left), &filled(right));
        let (Some(a), Some(b)) = (left.shape.index(on), right.shape.index(on)) else {
            let none = if keep { left.len() } else { 0 };
            return if none == 0 { Ok(table(left.each_col(|c| c.range(0, 0)))) } else { err(format!("the table has no column '{on}'")) };
        };
        let mut spots: IndexMap<Key, Vec<usize>, FxBuildHasher> = Default::default();
        for i in 0..right.len() {
            spots.entry(self.key(&right.cols[b].at(i))?).or_default().push(i);
        }
        let mut pairs: Vec<(usize, Option<usize>)> = vec![];
        for i in 0..left.len() {
            match spots.get(&self.key(&left.cols[a].at(i))?) {
                Some(found) => pairs.extend(found.iter().map(|j| (i, Some(*j)))),
                None if keep => pairs.push((i, None)),
                None => {}
            }
        }
        let mine: Vec<usize> = pairs.iter().map(|(i, _)| *i).collect();
        let mut out = left.each_col(|c| c.gather(&mine));
        let mut names = out.shape.names.clone();
        for (k, name) in right.shape.names.iter().enumerate().filter(|(k, _)| *k != b) {
            let from = &right.cols[k];
            let values: Vec<Value> = pairs.iter().map(|(_, j)| j.map_or(Value::Missing, |j| from.at(j))).collect();
            names.push(name.clone());
            out.cols.push(Col::from(values));
        }
        out.shape = Shape::new(&names);
        Ok(table(out))
    }

    fn at_least(&mut self, v: &Value, name: u16, least: f64) -> Result<usize> {
        match v {
            Value::Num(n) if n.fract() == 0.0 && *n >= least => Ok(*n as usize),
            v => {
                let shown = self.pretty(v);
                err(format!("{} wants a whole number of at least {least}, got {shown}", sym::name(name)))
            }
        }
    }

    fn table_method(
        &mut self,
        t: &Rc<RefCell<Table>>,
        name: u16,
        args: &[Value],
        named: &[(Rc<str>, Value)],
    ) -> Result<Option<Value>> {
        let row = |i: usize| {
            let t = t.borrow();
            (i < t.len()).then(|| t.row(i))
        };
        let pick = |spots: &[usize]| table(t.borrow().each_col(|c| c.gather(spots)));
        let part = |a: usize, b: usize| table(t.borrow().each_col(|c| c.range(a, b)));
        let len = t.borrow().len();
        Ok(Some(match (name, args) {
            (sym::ROWS, []) => Value::list((0..len).filter_map(row).collect()),
            (sym::PUSH, [v]) => {
                let Value::Record(r) = v else {
                    let shown = self.pretty(v);
                    return err(format!("a table's row is a record, got {shown}"));
                };
                self.changes(&Value::Table(t.clone()));
                let t = &mut *t.borrow_mut();
                if t.cols.is_empty() {
                    // The row's own order, less whatever the declared type
                    // does not name.
                    t.shape = r.shape.kept(Some(&t.shape));
                    t.cols = row_values(&t.shape, r)?.into_iter().map(|v| Col::from(vec![v])).collect();
                } else {
                    let row = row_values(&t.shape, r)?;
                    t.cols.iter_mut().zip(row).for_each(|(c, v)| c.push(v));
                }
                Value::Nil
            }
            (sym::MAP, [f]) => Value::Col(Rc::new(Col::from(self.mapped(f, len, &row)?))),
            (sym::FILTER, [f]) => pick(&self.kept(f, len, &row)?),
            (sym::WITH, []) => {
                let mut out = t.borrow().each_col(Col::clone);
                for (field, values) in named {
                    let one = !matches!(values, Value::Col(_) | Value::List(_));
                    let whole = one.then(|| Value::list(vec![values.clone(); len]));
                    put_column(&mut out, field, whole.as_ref().unwrap_or(values), true)?;
                }
                table(out)
            }
            (sym::JOIN | sym::LEFT_JOIN, [Value::Table(other)]) => {
                let on = option(named, "on").map_or(Ok(""), Value::as_str)?;
                self.joined(&t.borrow(), &other.borrow(), on, name == sym::LEFT_JOIN)?
            }
            (sym::SORT, []) if option(named, "by").is_some() => {
                let desc = matches!(option(named, "desc"), Some(Value::Bool(true)));
                let keys = self.mapped(option(named, "by").unwrap_or(&Value::Nil), len, &row)?;
                pick(&self.sorted(&keys, desc)?)
            }
            (sym::GROUP_BY, [f]) => {
                let groups = self.grouped(f, len, &row)?;
                let groups: Map = groups.into_iter().map(|(k, spots)| (k, pick(&spots))).collect();
                Value::Map(Rc::new(RefCell::new(groups)))
            }
            (sym::TAKE, [n]) => part(0, self.at_least(n, name, 0.0)?.min(len)),
            (sym::DROP, [n]) => part(self.at_least(n, name, 0.0)?.min(len), len),
            (sym::CHUNK, [n]) => {
                let size = self.at_least(n, name, 1.0)?;
                Value::list((0..len).step_by(size).map(|a| part(a, (a + size).min(len))).collect())
            }
            (sym::WINDOWS, [n]) => {
                let size = self.at_least(n, name, 1.0)?;
                Value::list((size..=len).map(|end| part(end - size, end)).collect())
            }
            _ => return Ok(None),
        }))
    }

    /// A number wanted as a distribution stays a number, so it answers too.
    fn dist_method(
        &mut self,
        v: &Value,
        name: u16,
        args: &[Value],
        named: &[(Rc<str>, Value)],
    ) -> Result<Option<Value>> {
        match (name, args) {
            (sym::MAP, [f]) => return self.dist_map(v, f).map(Some),
            (sym::MEAN | sym::SD, []) => {
                let d = self.a_dist(v, &sym::name(name))?;
                return Ok(Some(Value::Num(if name == sym::MEAN { self.mean(&d)? } else { self.sd(&d)? })));
            }
            _ => {}
        }
        let level = args.first().or_else(|| option(named, "level"));
        let ps = match (name, args) {
            (sym::QUANTILE, [p]) => vec![p.as_num()?],
            (sym::QUANTILE, []) => match option(named, "p") {
                Some(p) => vec![p.as_num()?],
                None => return Ok(None),
            },
            (sym::MEDIAN, []) => vec![0.5],
            (sym::INTERVAL, [] | [_]) => {
                let level = level.map_or(Ok(0.9), Value::as_num)?;
                if !(0.0..=1.0).contains(&level) {
                    return err("interval wants a level between 0 and 1");
                }
                vec![(1.0 - level) / 2.0, (1.0 + level) / 2.0]
            }
            _ => return Ok(None),
        };
        let d = self.a_dist(v, &sym::name(name))?;
        Ok(Some(match self.quantiles(&d, &ps)?[..] {
            [low, high] => {
                let shape = Shape::new(&[Rc::from("low"), Rc::from("high")]);
                Value::record(&shape, vec![Value::Num(low), Value::Num(high)])
            }
            [x, ..] => Value::Num(x),
            [] => Value::Missing,
        }))
    }

    fn column_method(&mut self, c: &Rc<Col>, name: u16, args: &[Value]) -> Result<Option<Value>> {
        let nums = |c: &Col| match c {
            Col::Num(v) => Ok(v.clone()),
            c => c.iter().map(|v| v.as_num()).collect::<Result<Vec<f64>>>().map(Rc::new),
        };
        let bools = |c: &Col| c.iter().map(|v| v.as_bool()).collect::<Result<Vec<bool>>>();
        Ok(Some(match (name, args) {
            (sym::LIST, []) => match &**c {
                Col::Num(v) => Value::nums(v.to_vec()),
                c => Value::list(c.iter().collect()),
            },
            (sym::MAP, [f]) => {
                let out = self.mapped(f, c.len(), &|i| Some(c.at(i)))?;
                Value::Col(Rc::new(Col::from(out)))
            }
            (sym::SUM, []) if matches!(&**c, Col::Any(v) if traced(v)) => self.trace_sum(&c.iter().collect::<Vec<_>>())?,
            (sym::SUM, []) => Value::Num(sum(nums(c)?.iter().copied())),
            (sym::MEAN | sym::SD | sym::MEDIAN, []) => self.averaged(&Value::Col(c.clone()), name)?,
            (sym::CUMSUM, []) => Value::Col(Rc::new(Col::Num(Rc::new(average::running(&nums(c)?))))),
            (sym::MIN | sym::MAX, []) => self.extreme_of(&c.iter().collect::<Vec<_>>(), name == sym::MIN)?,
            (sym::ANY, []) => Value::Bool(bools(c)?.contains(&true)),
            (sym::ALL, []) => Value::Bool(!bools(c)?.contains(&false)),
            (sym::COUNT, []) => Value::Num(bools(c)?.iter().filter(|b| **b).count() as f64),
            _ => return Ok(None),
        }))
    }
}
