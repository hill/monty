//! The functions every program has.

use crate::sym;
use crate::code::CallSite;
use crate::foreign::{Pointer, Slot};
use crate::host::{self, stdin, tail, watch};
use crate::json;
use crate::machine::{row_values, table, Args, Machine, LINELESS};
use crate::media;
use crate::ops::seconds;
use crate::service::{Layer, Service};
use crate::text;
use crate::trace::{spoil, untraceable};
use crate::value::{Col, Dist, Key, Map, Object, Sampler, Set, Shape, Table};
use crate::{Error, Result, Value};
use monty_syntax::ast::BinOp;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

type Body = fn(&mut Machine, &[Value]) -> Result<Value>;

pub struct Builtin {
    pub name: &'static str,
    /// Parameter names, with `?` after one that may be left out. A lone `*`
    /// takes any number.
    params: &'static str,
    pub(crate) call: Body,
}

impl Builtin {
    pub(crate) const fn new(name: &'static str, params: &'static str, call: Body) -> Builtin {
        Builtin { name, params, call }
    }

    /// Lines arguments up with parameters. One left out is `Unset`.
    pub(crate) fn bind(&self, args: Args, site: Option<&CallSite>) -> Result<Args> {
        let positional = site.map_or(args.len(), |s| s.positional);
        let names = site.map_or(&[][..], |s| &s.names);
        let own = self.name;
        if self.params == "*" {
            return match names.first() {
                Some(n) => err(format!("{own} has no parameter '{n}'")),
                None => Ok(args),
            };
        }
        let params = || self.params.split_whitespace().map(|p| p.trim_end_matches('?'));
        let count = params().count();
        if positional > count {
            let counting = if site.is_some_and(|s| s.piped) { ", counting the piped value" } else { "" };
            return err(format!("{own} wants at most {count} arguments, got {positional}{counting}"));
        }
        let mut out = args;
        let named: Vec<Value> = out.drain(positional..).collect();
        out.resize(count, Value::Unset);
        for (name, v) in names.iter().zip(named) {
            let Some(at) = params().position(|p| p == &**name) else {
                return err(format!("{own} has no parameter '{name}'"));
            };
            if !matches!(out[at], Value::Unset) {
                return err(format!("parameter '{name}' is given twice"));
            }
            out[at] = v;
        }
        for (p, v) in self.params.split_whitespace().zip(&out) {
            if matches!(v, Value::Unset) && !p.ends_with('?') {
                return err(format!("{own} is missing argument '{p}'"));
            }
        }
        Ok(out)
    }
}

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

fn given(v: &Value) -> Option<&Value> {
    (!matches!(v, Value::Unset)).then_some(v)
}

/// A chosen presentation of a value, still a value.
pub struct View {
    pub(crate) kind: &'static str,
    pub(crate) value: Value,
}

impl Object for View {
    fn type_name(&self) -> &str {
        "View"
    }

    fn present(&self) -> String {
        format!("<{}>", self.kind)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn view(kind: &'static str, v: &Value) -> Result<Value> {
    Ok(Value::object(View { kind, value: v.clone() }))
}

/// A record of distributions as one distribution of records, which the
/// compiler asks for where a record literal is wanted as a `Dist`.
pub static JOINT: Builtin = Builtin::new("joint", "parts", |m, a| Ok(m.joint(&a[0])));

impl Machine {
    pub(crate) fn view_text(&mut self, view: &View) -> String {
        if let ("histogram", Value::Dist(d)) = (view.kind, &view.value) {
            return self.histogram(d).unwrap_or_else(|e| e.message);
        }
        self.pretty(&view.value)
    }

    pub(crate) fn a_dist(&mut self, v: &Value, who: &str) -> Result<Rc<Dist>> {
        match self.certain(v) {
            Some(d) => Ok(d),
            None => {
                let shown = self.pretty(v);
                err(format!("{who} wants a distribution, got {shown}"))
            }
        }
    }

    /// A function of one number over a number, a distribution or a column.
    fn each(&mut self, v: &Value, f: &dyn Fn(f64) -> f64, name: &str) -> Result<Value> {
        match v {
            Value::Num(n) => Ok(Value::Num(f(*n))),
            Value::Sym(_) => self.trace_each(name, v),
            Value::Dur(n) if name == "abs" => Ok(Value::Dur(f(*n))),
            Value::Dist(_) => self.lift_with(v, None, &mut |_, x, _| Ok(Value::Num(f(x.as_num()?)))),
            Value::Col(c) => Ok(Value::Col(Rc::new(match &**c {
                Col::Num(v) => Col::Num(Rc::new(v.iter().map(|x| f(*x)).collect())),
                c => Col::from(c.iter().map(|x| x.as_num().map(|x| Value::Num(f(x)))).collect::<Result<Vec<_>>>()?),
            }))),
            v => {
                let shown = self.pretty(v);
                err(format!("{name} wants a number, got {shown}"))
            }
        }
    }
}

/// The numbers of a list or a column, or None for anything else.
pub(crate) fn data(v: &Value, name: &str, least: usize) -> Result<Option<Vec<f64>>> {
    let xs = match v {
        Value::List(l) => l.borrow().to_values().iter().map(Value::as_num).collect::<Result<Vec<f64>>>()?,
        Value::Col(c) => match &**c {
            Col::Num(v) => v.to_vec(),
            c => c.iter().map(|x| x.as_num()).collect::<Result<_>>()?,
        },
        _ => return Ok(None),
    };
    if xs.len() < least {
        let s = if least == 1 { "" } else { "s" };
        return err(format!("{name} wants at least {least} value{s}, got {}", xs.len()));
    }
    Ok(Some(xs))
}

static BUILTINS: &[Builtin] = &[
    Builtin::new("print", "*", |m, a| {
        let mut out = String::new();
        for (i, v) in a.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(&m.display(v));
        }
        out.push('\n');
        m.emit(&out);
        Ok(Value::Nil)
    }),
    Builtin::new("len", "value", |m, a| {
        let n = match &a[0] {
            Value::Str(s) => s.len(),
            Value::List(l) => l.borrow().len(),
            Value::Tuple(t) => t.len(),
            Value::Map(x) => x.borrow().len(),
            Value::Set(x) => x.borrow().len(),
            Value::Table(t) => t.borrow().len(),
            Value::Col(c) => c.len(),
            Value::Record(r) => r.shape.names.len(),
            v => {
                let shown = m.pretty(v);
                return err(format!("{shown} has no length"));
            }
        };
        Ok(Value::Num(n as f64))
    }),
    Builtin::new("Map", "items?", make_map),
    Builtin::new("Set", "items?", |m, a| {
        let mut out = Set::default();
        match given(&a[0]) {
            None => {}
            Some(Value::Set(from)) => out = from.borrow().clone(),
            Some(v) => {
                for v in v.to_values()? {
                    out.insert(m.key(&v)?);
                }
            }
        }
        Ok(Value::Set(Rc::new(RefCell::new(out))))
    }),
    Builtin::new("Table", "source? row?", make_table),
    Builtin::new("Column", "items", |_, a| match &a[0] {
        Value::Col(c) => Ok(Value::Col(c.clone())),
        v => Ok(Value::Col(Rc::new(Col::from(v.to_values()?)))),
    }),
    Builtin::new("fields", "record", |m, a| {
        let names = |s: &Shape| Value::list(s.names.iter().map(|n| Value::str(&**n)).collect());
        match &a[0] {
            Value::Record(r) => Ok(names(&r.shape)),
            Value::Table(t) => Ok(names(&t.borrow().shape)),
            v => {
                let shown = m.pretty(v);
                err(format!("fields wants a record or a table, got {shown}"))
            }
        }
    }),
    Builtin::new("fail", "message", |m, a| Err(Error::new(m.display(&a[0]), LINELESS))),
    Builtin::new("json_of", "value", |m, a| Ok(Value::Json(Rc::new(m.json_of(&a[0])?)))),
    Builtin::new("json_object", "names values", |m, a| {
        let (names, values) = (a[0].to_values()?, a[1].to_values()?);
        if names.len() != values.len() {
            let (n, v) = (names.len(), values.len());
            return err(format!("json_object wants as many values as names, got {n} and {v}"));
        }
        let mut out = serde_json::Map::new();
        for (n, v) in names.iter().zip(&values) {
            out.insert(n.as_str()?.into(), m.json_of(v)?);
        }
        Ok(Value::Json(Rc::new(out.into())))
    }),
    Builtin::new("cell", "", |_, _| Ok(Value::object(Slot::default()))),
    Builtin::new("cell_ptr", "cell", |_, a| match a[0].downcast::<Slot>() {
        Ok(slot) => Ok(slot.pointer()),
        Err(_) => err("cell_ptr wants a cell"),
    }),
    Builtin::new("cell_str", "cell", |_, a| match a[0].downcast::<Slot>() {
        Ok(slot) => slot.text(),
        Err(_) => err("cell_str wants a cell"),
    }),
    Builtin::new("ptr_of", "address", |_, a| match a[0] {
        Value::Num(n) => Ok(Value::object(Pointer(n as i64 as usize))),
        _ => err("ptr_of wants a number"),
    }),
    Builtin::new("null", "", |_, _| Ok(Value::object(Pointer(0)))),
    Builtin::new("is_null", "pointer", |_, a| match a[0].downcast::<Pointer>() {
        Ok(p) => Ok(Value::Bool(p.0 == 0)),
        Err(_) => err("is_null wants a pointer"),
    }),
    Builtin::new("range", "start stop? step?", |m, a| {
        let args: Vec<Value> = a.iter().filter_map(given).cloned().collect();
        let (start, stop, step) = m.range_bounds(&args)?;
        let n = ((stop - start) / step).ceil().max(0.0);
        if n > 1e9 {
            return err(format!("a list of {n} numbers does not fit in memory"));
        }
        Ok(Value::nums((0..n as usize).map(|i| start + i as f64 * step).collect()))
    }),
    Builtin::new("files", "pattern", |m, a| m.world("Fs", "files", a)),
    Builtin::new("read", "path", |m, a| m.world("Fs", "read", a)),
    Builtin::new("beside", "path", |m, a| {
        let module = m.frames.last().and_then(|f| f.closure.proto.module.path.as_deref());
        match module.and_then(std::path::Path::parent) {
            // Joining an absolute path gives that path.
            Some(folder) => Ok(Value::str(folder.join(a[0].as_str()?).to_string_lossy())),
            None => Ok(a[0].clone()),
        }
    }),
    Builtin::new("connect", "host port timeout? tls?", |m, a| {
        let args = [
            a[0].clone(),
            a[1].clone(),
            given(&a[2]).cloned().unwrap_or(Value::Dur(10.0)),
            given(&a[3]).cloned().unwrap_or(Value::Bool(false)),
        ];
        m.world("Net", "connect", &args)
    }),
    Builtin::new("serve", "port", |m, a| m.world("Net", "serve", a)),
    Builtin::new("stdin", "", |_, _| Ok(stdin())),
    Builtin::new("tail", "path", |_, a| tail(a[0].as_str()?)),
    Builtin::new("watch", "pattern", |_, a| Ok(watch(a[0].as_str()?))),
    Builtin::new("json", "path", |m, a| {
        let text = m.world("Fs", "read", a)?;
        json::parse(text.as_str()?, Some(a[0].as_str()?))
    }),
    Builtin::new("json_text", "text", |_, a| json::parse(a[0].as_str()?, None)),
    Builtin::new("image", "path", media::image),
    Builtin::new("rgb", "r g b a?", media::rgb),
    Builtin::new("colour", "hex", media::colour),
    Builtin::new("paint", "width height f", media::paint),
    Builtin::new("audio", "path", media::audio),
    Builtin::new("video", "path", media::video),
    Builtin::new("gauss", "mu sigma", |m, a| match a {
        [Value::Sym(_), _] | [_, Value::Sym(_)] => {
            m.trace_law(Sampler::Gauss(0.0, 1.0), a, &[(1, BinOp::Gt, 0.0)])
        }
        _ => m.gauss(a[0].as_num()?, a[1].as_num()?),
    }),
    Builtin::new("uniform", "a b", |m, a| m.uniform(a[0].as_num()?, a[1].as_num()?)),
    Builtin::new("bernoulli", "p", |m, a| match &a[0] {
        Value::Sym(_) => m.trace_law(Sampler::Bernoulli(0.5), a, &[(0, BinOp::Ge, 0.0), (0, BinOp::Le, 1.0)]),
        p => m.bernoulli(p.as_num()?),
    }),
    Builtin::new("choice", "options", |m, a| m.choice(a[0].to_values()?)),
    Builtin::new("sample", "d", |m, a| {
        let d = m.a_dist(&a[0], "sample")?;
        m.sample(&d)
    }),
    Builtin::new("mean", "d", |m, a| {
        if matches!(a[0], Value::List(_) | Value::Col(_)) {
            return m.averaged(&a[0], sym::MEAN);
        }
        let d = m.a_dist(&a[0], "mean")?;
        m.mean(&d).map(Value::Num)
    }),
    Builtin::new("sd", "d", |m, a| {
        if matches!(a[0], Value::List(_) | Value::Col(_)) {
            return m.averaged(&a[0], sym::SD);
        }
        let d = m.a_dist(&a[0], "sd")?;
        m.sd(&d).map(Value::Num)
    }),
    Builtin::new("p", "d", |m, a| m.prob(&a[0]).map(Value::Num)),
    Builtin::new("prob", "d", |m, a| m.prob(&a[0]).map(Value::Num)),
    Builtin::new("given", "d condition", |m, a| m.given(&a[0], &a[1])),
    Builtin::new("observe", "d value sd?", |m, a| {
        let d = m.a_dist(&a[0], "observe")?;
        let noise = given(&a[2]).map(Value::as_num).transpose()?;
        m.observe(&d, a[1].as_num()?, noise)
    }),
    Builtin::new("ess", "d", |m, a| {
        let d = m.a_dist(&a[0], "ess")?;
        m.ess(&d).map(Value::Num)
    }),
    Builtin::new("hist", "d", |m, a| match &a[0] {
        Value::Num(_) => view("histogram", &Value::Dist(m.a_dist(&a[0], "hist")?)),
        v => view("histogram", v),
    }),
    Builtin::new("boxplot", "d", |_, a| view("boxplot", &a[0])),
    Builtin::new("density", "d", |_, a| view("density", &a[0])),
    // Outside a notebook nobody can move a slider, so it is its value. A
    // notebook passes the name the slider is bound to.
    Builtin::new("slider", "minimum maximum value? step? label? binding?", |m, a| {
        let (low, high) = (a[0].as_num()?, a[1].as_num()?);
        let value = given(&a[2]).map_or(Ok(low), Value::as_num)?;
        if high < low {
            return err("slider maximum must be at least its minimum");
        }
        if !(low..=high).contains(&value) {
            return err("slider value must be between its minimum and maximum");
        }
        if given(&a[3]).map(Value::as_num).transpose()?.is_some_and(|s| s <= 0.0) {
            return err("slider step must be positive");
        }
        let Some(binding) = given(&a[5]) else { return Ok(Value::Num(value)) };
        let binding = binding.as_str()?.to_string();
        let default = value;
        let value = m.moved.get(&binding).map_or(default, |v| v.clamp(low, high));
        if m.tracing.is_some() {
            spoil();
        }
        m.sliders.push(crate::Slider {
            binding,
            minimum: low,
            maximum: high,
            value,
            default,
            step: given(&a[3]).map(Value::as_num).transpose()?,
            label: given(&a[4]).map(|l| l.as_str().map(str::to_string)).transpose()?,
        });
        Ok(Value::Num(value))
    }),
    Builtin::new("seed", "n", |m, a| {
        if m.tracing.is_some() {
            spoil();
        }
        m.seed(a[0].as_num()?.abs() as u64);
        Ok(Value::Nil)
    }),
    Builtin::new("min", "*", |m, a| extreme(m, a, true)),
    Builtin::new("max", "*", |m, a| extreme(m, a, false)),
    Builtin::new("abs", "value", |m, a| m.each(&a[0], &f64::abs, "abs")),
    Builtin::new("round", "value places?", |m, a| {
        let places = match given(&a[1]) {
            None => return m.each(&a[0], &f64::round_ties_even, "round"),
            Some(_) if m.tracing.is_some() => return untraceable(),
            Some(Value::Num(n)) if n.fract() == 0.0 => n.clamp(-400.0, 400.0) as i32,
            Some(v) => {
                let shown = m.pretty(v);
                return err(format!("round wants a whole number of places, got {shown}"));
            }
        };
        m.each(&a[0], &|x| text::round(x, places), "round")
    }),
    Builtin::new("floor", "value", |m, a| m.each(&a[0], &f64::floor, "floor")),
    Builtin::new("str", "value places?", |m, a| match (&a[0], given(&a[1])) {
        (Value::Num(n), Some(places)) => match places {
            Value::Num(p) if p.fract() == 0.0 && (0.0..=300.0).contains(p) => Ok(Value::str(text::fixed(*n, *p as usize))),
            v => {
                let shown = m.pretty(v);
                err(format!("str wants a whole number of places from 0 to 300, got {shown}"))
            }
        },
        (v, _) => match v {
        Value::Str(_) => Ok(a[0].clone()),
            v => Ok(Value::str(m.pretty(v))),
        },
    }),
    Builtin::new("num", "value", |m, a| {
        let n = match &a[0] {
            Value::Bool(b) => Some(f64::from(*b)),
            Value::Str(s) => crate::convert::parse_number(s.as_str()),
            v => seconds(v),
        };
        if let Some(n) = n {
            return Ok(Value::Num(n));
        }
        let shown = m.pretty(&a[0]);
        err(format!("num cannot read {shown}"))
    }),
    Builtin::new("ord", "ch", |m, a| {
        let mut chars = a[0].as_str().unwrap_or_default().chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return Ok(Value::Num(f64::from(c as u32)));
        }
        let shown = m.pretty(&a[0]);
        err(format!("ord wants a single character, got {shown}"))
    }),
    Builtin::new("chr", "code", |m, a| {
        let n = a[0].as_num()?.trunc();
        let c = if (0.0..=1_114_111.0).contains(&n) { char::from_u32(n as u32) } else { None };
        c.map(|c| m.letter(c)).ok_or_else(|| Error::new(format!("chr has no character for {}", text::number(n)), 0))
    }),
    Builtin::new("MemFs", "files", |m, a| {
        // Shared, so a program can look at the files afterwards.
        let files = if let Value::Map(_) = &a[0] { a[0].clone() } else { make_map(m, a)? };
        let module = m.inner_module("std:host", crate::memfs::SOURCE)?;
        let layer = module.globals.lookup("MemFs").unwrap_or(Value::Nil);
        Ok(layer.downcast::<Layer>()?.with([files].into_iter().collect()))
    }),
];

fn extreme(m: &mut Machine, a: &[Value], least: bool) -> Result<Value> {
    if a.is_empty() {
        return err(format!("{} wants at least one value", if least { "min" } else { "max" }));
    }
    m.extreme_of(a, least)
}

fn make_map(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let mut out = Map::default();
    match given(&a[0]) {
        None => {}
        Some(Value::Map(from)) => out = from.borrow().clone(),
        Some(Value::Record(r)) => {
            for (n, v) in r.shape.names.iter().zip(r.values.borrow().iter()) {
                out.insert(Key(Value::str(&**n)), v.clone());
            }
        }
        Some(v) => {
            for pair in v.to_values()? {
                let parts = match &pair {
                    Value::Tuple(t) => t.to_vec(),
                    v => v.to_values().unwrap_or_default(),
                };
                let [k, v] = &parts[..] else {
                    let shown = m.pretty(&pair);
                    return err(format!("Map wants pairs of a key and a value, got {shown}"));
                };
                out.insert(m.key(k)?, v.clone());
            }
        }
    }
    Ok(Value::Map(Rc::new(RefCell::new(out))))
}

fn make_table(m: &mut Machine, a: &[Value]) -> Result<Value> {
    // The compiler passes a row of the declared type where it knows one.
    let wanted = given(&a[1]).and_then(|v| if let Value::Record(r) = v { Some(r.shape.clone()) } else { None });
    let empty = || Table { shape: wanted.clone().unwrap_or_else(|| Shape::new::<&str>(&[])), cols: vec![] };
    Ok(table(match given(&a[0]) {
        None => empty(),
        Some(Value::Record(r)) => {
            let col = |v: &Value| match v {
                Value::Col(c) => Ok((**c).clone()),
                v => v.to_values().map(Col::from),
            };
            let cols = r.values.borrow().iter().map(col).collect::<Result<Vec<_>>>()?;
            if cols.iter().any(|c| c.len() != cols[0].len()) {
                let has = r.shape.names.iter().zip(&cols).map(|(n, c)| format!("{n} has {}", c.len()));
                let shown = has.collect::<Vec<_>>().join(", ");
                return err(format!("a table's columns must be the same length, {shown}"));
            }
            Table { shape: r.shape.clone(), cols }
        }
        Some(Value::Table(t)) => t.borrow().each_col(Col::clone),
        Some(v) => {
            let rows = v.to_values()?;
            let Some(Value::Record(first)) = rows.first() else {
                let Some(v) = rows.first() else { return Ok(table(empty())) };
                let shown = m.pretty(v);
                return err(format!("a table's row is a record, got {shown}"));
            };
            let shape = first.shape.kept(wanted.as_deref());
            let mut cols: Vec<Vec<Value>> = shape.names.iter().map(|_| Vec::with_capacity(rows.len())).collect();
            for row in &rows {
                let Value::Record(r) = row else {
                    let shown = m.pretty(row);
                    return err(format!("a table's row is a record, got {shown}"));
                };
                cols.iter_mut().zip(row_values(&shape, r)?).for_each(|(c, v)| c.push(v));
            }
            Table { shape, cols: cols.into_iter().map(Col::from).collect() }
        }
    }))
}

pub fn find(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.name == name)
}

/// What a name means in a program that never declared it.
pub fn value(name: &str) -> Option<Value> {
    if host::is_service(name) {
        return Some(Value::object(Service::host(name)));
    }
    find(name).map(Value::Builtin)
}

/// Whether a value is one a program has without declaring it.
pub fn is_ambient(v: &Value) -> bool {
    match v {
        Value::Builtin(_) => true,
        v => v.downcast::<Service>().is_ok_and(|s| s.host),
    }
}
