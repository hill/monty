//! What stands between the algorithms and monty's values.

use super::super::codes::{code, Code};
use super::super::kmers;
use super::super::seq::{Nuc, Protein, Quality, DNA_LETTERS, RNA_LETTERS};
use monty_vm::native::{Host, NativeFn};
use monty_vm::value::{Dist, DistSamples, List, Object, Record, Shape};
use monty_vm::{Error, Result, Value};
use std::any::Any;
use std::cell::{RefCell, RefMut};
use std::rc::Rc;

pub type Natives = [(&'static str, NativeFn)];

/// How many records cross into monty at a time.
pub const BATCH: usize = 256;

pub fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

pub struct Dna(pub Nuc);
pub struct Rna(pub Nuc);

impl Object for Dna {
    fn type_name(&self) -> &str {
        "Dna"
    }
    fn present(&self) -> String {
        self.0.letters(DNA_LETTERS)
    }
    fn places(&self) -> Option<usize> {
        Some(self.0.len())
    }
    fn part(&self, a: usize, b: usize) -> Option<Value> {
        Some(put_dna(self.0.slice(a, b)))
    }
    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Dna>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Object for Rna {
    fn type_name(&self) -> &str {
        "Rna"
    }
    fn present(&self) -> String {
        self.0.letters(RNA_LETTERS)
    }
    fn places(&self) -> Option<usize> {
        Some(self.0.len())
    }
    fn part(&self, a: usize, b: usize) -> Option<Value> {
        Some(put_rna(self.0.slice(a, b)))
    }
    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Rna>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Object for Protein {
    fn type_name(&self) -> &str {
        "Protein"
    }
    fn present(&self) -> String {
        self.text()
    }
    fn places(&self) -> Option<usize> {
        Some(self.len())
    }
    fn part(&self, a: usize, b: usize) -> Option<Value> {
        Some(Value::object(self.slice(a, b)))
    }
    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Protein>().is_some_and(|o| o.letters() == self.letters())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Object for Quality {
    fn type_name(&self) -> &str {
        "Quality"
    }
    fn present(&self) -> String {
        self.text()
    }
    fn places(&self) -> Option<usize> {
        Some(self.0.len())
    }
    fn part(&self, a: usize, b: usize) -> Option<Value> {
        Some(Value::object(Quality(self.0[a..b].into())))
    }
    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Quality>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A value that changes as it is used, such as an open file.
pub struct Held<T> {
    name: &'static str,
    inner: RefCell<T>,
}

impl<T: 'static> Object for Held<T> {
    fn type_name(&self) -> &str {
        self.name
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn hold<T: 'static>(name: &'static str, inner: T) -> Value {
    Value::object(Held { name, inner: RefCell::new(inner) })
}

pub fn held<T: 'static>(v: &Value) -> Result<RefMut<'_, T>> {
    let cell = v.downcast::<Held<T>>()?;
    cell.inner.try_borrow_mut().map_err(|_| Error::new(format!("this {} is already in use", cell.name), 0))
}

pub fn dna(v: &Value) -> Result<&Nuc> {
    v.downcast::<Dna>().map(|d| &d.0)
}

pub fn rna(v: &Value) -> Result<&Nuc> {
    v.downcast::<Rna>().map(|d| &d.0)
}

pub fn put_dna(n: Nuc) -> Value {
    Value::object(Dna(n))
}

pub fn put_rna(n: Nuc) -> Value {
    Value::object(Rna(n))
}

pub fn num(n: usize) -> Value {
    Value::Num(n as f64)
}

pub fn text(s: &str) -> Value {
    Value::str(s)
}

pub fn opt_text(s: Option<&str>) -> Value {
    Value::opt(s.map(text))
}

pub fn texts(items: &[String]) -> Value {
    Value::list(items.iter().map(|s| text(s)).collect())
}

pub fn strings(v: &Value) -> Result<Vec<String>> {
    v.to_values()?.iter().map(|s| Ok(s.as_str()?.to_string())).collect()
}

pub fn grid(rows: &[Vec<f64>]) -> Value {
    Value::list(rows.iter().map(|r| Value::nums(r.clone())).collect())
}

pub fn read_grid(v: &Value) -> Result<Vec<Vec<f64>>> {
    v.to_values()?.iter().map(Value::to_nums).collect()
}

pub fn record(names: &[&str], values: Vec<Value>) -> Value {
    Value::record(&Shape::new(names), values)
}

pub fn strand(reverse: bool) -> Value {
    text(if reverse { "-" } else { "+" })
}

pub fn genetic_code(v: &Value) -> Result<&'static Code> {
    let id = v.as_count("a genetic code")?;
    code(id as u32).ok_or_else(|| {
        Error::new(format!("NCBI has no genetic code {id}"), 0).hint("1 is the standard code, 2 the vertebrate mitochondrial and 11 the bacterial")
    })
}

pub fn word_size(v: &Value) -> Result<usize> {
    match v.as_count("k")? {
        k @ 1..=kmers::MAX_K => Ok(k),
        k => err(format!("k is {k}, and has to be from 1 to {}", kmers::MAX_K)),
    }
}

pub fn small(v: &Value, what: &str) -> Result<u8> {
    Ok(v.as_count(what)?.min(255) as u8)
}

/// The two ends of a slice, checked against a length.
pub fn ends(a: &Value, b: &Value, len: usize) -> Result<(usize, usize)> {
    let (a, b) = (a.as_count("a start")?, b.as_count("an end")?);
    if a > b || b > len {
        return err(format!("{a} to {b} is not inside a sequence of {len}"));
    }
    Ok((a, b))
}

/// The fields of a record argument.
pub struct Row<'a>(&'a Record);

impl<'a> Row<'a> {
    pub fn new(v: &'a Value) -> Result<Row<'a>> {
        match v {
            Value::Record(r) => Ok(Row(r)),
            _ => err("expected a record"),
        }
    }
    pub fn get(&self, name: &str) -> Result<Value> {
        self.0.get(name).ok_or_else(|| Error::new(format!("this record has no field '{name}'"), 0))
    }
    /// The field, or None when it is missing or the record has no such field.
    pub fn opt(&self, name: &str) -> Option<Value> {
        self.0.get(name).filter(|v| !matches!(v, Value::Missing))
    }
    pub fn text(&self, name: &str) -> Result<String> {
        Ok(self.get(name)?.as_str()?.to_string())
    }
    pub fn opt_text(&self, name: &str) -> Result<Option<String>> {
        self.opt(name).map(|v| Ok(v.as_str()?.to_string())).transpose()
    }
    pub fn count(&self, name: &str) -> Result<usize> {
        self.get(name)?.as_count(name)
    }
    pub fn opt_num(&self, name: &str) -> Result<Option<f64>> {
        self.opt(name).map(|v| v.as_num()).transpose()
    }
    pub fn strings(&self, name: &str) -> Result<Vec<String>> {
        strings(&self.get(name)?)
    }
}

/// Visits every element of a list or a stream.
pub fn visit(host: &mut dyn Host, items: &Value, mut f: impl FnMut(&Value) -> Result<()>) -> Result<Value> {
    let mut n = 0;
    if let Value::List(l) = items {
        let l = l.borrow();
        n = l.len();
        match &*l {
            List::Any(v) => v.iter().try_for_each(&mut f)?,
            List::Nums(v) => v.iter().try_for_each(|x| f(&Value::Num(*x)))?,
        }
    } else {
        while let Some(v) = host.next(items)? {
            f(&v)?;
            n += 1;
        }
    }
    Ok(num(n))
}

/// Reads up to a batch of records from a reader that gives None at the end.
pub fn batch(mut next: impl FnMut() -> Result<Option<Value>>) -> Result<Value> {
    let mut out = Vec::with_capacity(BATCH);
    while out.len() < BATCH {
        match next()? {
            Some(v) => out.push(v),
            None => break,
        }
    }
    Ok(Value::list(out))
}

/// A distribution over a few answers with exact chances. The samples hold
/// each answer in proportion, to within one sample, and are shuffled so that
/// two separate distributions stay independent when they meet.
pub fn weighted(host: &mut dyn Host, options: &[Value], chances: &[f64], label: &str) -> Value {
    let n = host.samples().max(1);
    let offset = host.random();
    let mut samples: Vec<Value> = Vec::with_capacity(n);
    let (mut k, mut reach) = (0, chances[0]);
    for i in 0..n {
        let at = (i as f64 + offset) / n as f64;
        while at >= reach && k + 1 < options.len() {
            k += 1;
            reach += chances[k];
        }
        samples.push(options[k].clone());
    }
    for i in (1..n).rev() {
        let j = ((host.random() * (i + 1) as f64) as usize).min(i);
        samples.swap(i, j);
    }
    let samples = Rc::new(samples);
    Value::Dist(Rc::new(Dist {
        cache: Default::default(),
        // The buffer lives as long as the distribution, so no other living
        // one has its address.
        id: Rc::as_ptr(&samples) as usize,
        samples: DistSamples::Any(samples),
        factors: Vec::new(),
        label: Some(label.into()),
        via: None,
    }))
}
