//! Runtime values. Cloning one copies at most sixteen bytes.

use crate::native::{Host, NativeFn};
use crate::{Error, Result};
use indexmap::{IndexMap, IndexSet};
use rustc_hash::FxBuildHasher;
use std::any::Any;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub type Json = serde_json::Value;

#[derive(Clone)]
pub enum Value {
    Nil,
    Missing,
    Bool(bool),
    Num(f64),
    /// Seconds.
    Dur(f64),
    Str(Rc<Str>),
    List(Rc<RefCell<List>>),
    Tuple(Rc<Vec<Value>>),
    Record(Rc<Record>),
    Map(Rc<RefCell<Map>>),
    Set(Rc<RefCell<Set>>),
    Json(Rc<Json>),
    Dist(Rc<Dist>),
    Table(Rc<RefCell<Table>>),
    Col(Rc<Col>),
    Native(Rc<Native>),
    /// A closure, stream, module, layer, database handle or image. Anything
    /// the hot path never has to look inside.
    Object(Rc<Box<dyn Object>>),
}

/// Immutable text that knows whether a character is a byte, so indexing a
/// genome is one load and not a scan.
pub struct Str {
    text: Box<str>,
    ascii: bool,
}

impl Str {
    pub fn new(text: impl Into<Box<str>>) -> Self {
        let text = text.into();
        Str { ascii: text.is_ascii(), text }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_ascii(&self) -> bool {
        self.ascii
    }

    /// Length in characters.
    pub fn len(&self) -> usize {
        if self.ascii { self.text.len() } else { self.text.chars().count() }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Characters `a..b`, both already clamped to the length.
    pub fn slice(&self, a: usize, b: usize) -> &str {
        if a >= b {
            return "";
        }
        if self.ascii {
            return &self.text[a..b];
        }
        let at = |n| self.text.char_indices().nth(n).map_or(self.text.len(), |(i, _)| i);
        &self.text[at(a)..at(b)]
    }
}

/// A list packs its numbers for as long as it holds nothing else.
pub enum List {
    Nums(Vec<f64>),
    Any(Vec<Value>),
}

impl List {
    pub fn len(&self) -> usize {
        match self {
            List::Nums(v) => v.len(),
            List::Any(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, i: usize) -> Option<Value> {
        match self {
            List::Nums(v) => v.get(i).map(|n| Value::Num(*n)),
            List::Any(v) => v.get(i).cloned(),
        }
    }

    pub fn push(&mut self, value: Value) {
        match (&mut *self, value) {
            (List::Nums(v), Value::Num(n)) => v.push(n),
            (List::Any(v), value) if v.is_empty() && matches!(value, Value::Num(_)) => {
                let Value::Num(n) = value else { unreachable!("the guard matched a number") };
                *self = List::Nums(vec![n]);
            }
            (List::Any(v), value) => v.push(value),
            (List::Nums(_), value) => {
                self.boxed().push(value);
            }
        }
    }

    pub fn set(&mut self, i: usize, value: Value) {
        match (&mut *self, value) {
            (List::Nums(v), Value::Num(n)) => v[i] = n,
            (_, value) => self.boxed()[i] = value,
        }
    }

    /// The elements as values, unpacking for good if they were numbers.
    pub fn boxed(&mut self) -> &mut Vec<Value> {
        if let List::Nums(v) = self {
            *self = List::Any(v.iter().map(|n| Value::Num(*n)).collect());
        }
        let List::Any(v) = self else { unreachable!("the numbers were just unpacked") };
        v
    }

    pub fn to_values(&self) -> Vec<Value> {
        match self {
            List::Nums(v) => v.iter().map(|n| Value::Num(*n)).collect(),
            List::Any(v) => v.clone(),
        }
    }
}

impl From<Vec<Value>> for List {
    fn from(v: Vec<Value>) -> Self {
        if !v.is_empty() && v.iter().all(|x| matches!(x, Value::Num(_))) {
            return List::Nums(v.iter().map(|x| if let Value::Num(n) = x { *n } else { 0.0 }).collect());
        }
        List::Any(v)
    }
}

/// Field names, shared by every record built at one place in a program.
#[derive(Debug, PartialEq, Eq)]
pub struct Shape {
    pub names: Vec<Rc<str>>,
}

impl Shape {
    pub fn new<S: AsRef<str>>(names: &[S]) -> Rc<Shape> {
        Rc::new(Shape { names: names.iter().map(|n| Rc::from(n.as_ref())).collect() })
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| &**n == name)
    }
}

pub struct Record {
    pub shape: Rc<Shape>,
    pub values: RefCell<Vec<Value>>,
}

impl Record {
    pub fn get(&self, name: &str) -> Option<Value> {
        self.shape.index(name).map(|i| self.values.borrow()[i].clone())
    }
}

/// A value usable as a map key or set element: a number, string, bool,
/// duration, or a tuple of them.
#[derive(Clone)]
pub struct Key(pub Value);

impl Key {
    pub fn new(value: Value) -> Result<Key> {
        fn fits(v: &Value) -> bool {
            match v {
                Value::Num(_) | Value::Str(_) | Value::Bool(_) | Value::Dur(_) | Value::Missing => true,
                Value::Tuple(parts) => parts.iter().all(fits),
                _ => false,
            }
        }
        if fits(&value) { Ok(Key(value)) } else { Err(Error::new("this value cannot be a key", 0)) }
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Value::Num(a), Value::Num(b)) | (Value::Dur(a), Value::Dur(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a.text == b.text,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Missing, Value::Missing) => true,
            (Value::Tuple(a), Value::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| Key(x.clone()) == Key(y.clone()))
            }
            _ => false,
        }
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match &self.0 {
            // -0 and 0 are equal, so they have to hash alike.
            Value::Num(n) | Value::Dur(n) => (if *n == 0.0 { 0.0 } else { *n }).to_bits().hash(state),
            Value::Str(s) => s.text.hash(state),
            Value::Bool(b) => b.hash(state),
            Value::Tuple(parts) => parts.iter().for_each(|p| Key(p.clone()).hash(state)),
            _ => 0u8.hash(state),
        }
    }
}

pub type Map = IndexMap<Key, Value, FxBuildHasher>;
pub type Set = IndexSet<Key, FxBuildHasher>;

/// One buffer of a table. The buffer is shared, so a column read out of a
/// table costs nothing until one of the two is written to.
#[derive(Clone)]
pub enum Col {
    Num(Rc<Vec<f64>>),
    Bool(Rc<Vec<bool>>),
    Str(Rc<Vec<Rc<Str>>>),
    Any(Rc<Vec<Value>>),
}

pub struct Table {
    pub shape: Rc<Shape>,
    /// One per name in the shape, all of one length.
    pub cols: Vec<Col>,
}

/// Paired samples. Two distributions made from one share its samples by
/// index, which is what keeps `d - d` exactly zero.
pub struct Dist {
    pub samples: DistSamples,
    /// Each observation that weights the samples, once, by identity.
    pub factors: Vec<(usize, Rc<Vec<f64>>)>,
    pub id: usize,
    pub label: Option<Rc<str>>,
    pub via: Option<Rc<str>>,
}

pub enum DistSamples {
    Num(Rc<Vec<f64>>),
    Bool(Rc<Vec<bool>>),
    Any(Rc<Vec<Value>>),
}

pub struct Native {
    pub name: Rc<str>,
    pub call: NativeFn,
}

/// A value whose behaviour lives in Rust.
pub trait Object: Any {
    /// The monty type name, as a `native type` line declares it.
    fn type_name(&self) -> &str;

    /// The canonical presentation.
    fn present(&self) -> String {
        format!("<{}>", self.type_name())
    }

    fn attr(&self, _name: &str) -> Option<Value> {
        None
    }

    fn method(&self, _host: &mut dyn Host, name: &str, _args: &[Value]) -> Result<Value> {
        Err(Error::new(format!("{} has no method '{name}'", self.present()), 0))
    }

    fn as_any(&self) -> &dyn Any;
}

impl Value {
    pub fn str(text: impl Into<Box<str>>) -> Value {
        Value::Str(Rc::new(Str::new(text)))
    }

    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Rc::new(RefCell::new(List::from(items))))
    }

    pub fn nums(items: Vec<f64>) -> Value {
        Value::List(Rc::new(RefCell::new(List::Nums(items))))
    }

    pub fn record(shape: &Rc<Shape>, values: Vec<Value>) -> Value {
        debug_assert_eq!(shape.names.len(), values.len());
        Value::Record(Rc::new(Record { shape: shape.clone(), values: RefCell::new(values) }))
    }

    pub fn object(o: impl Object) -> Value {
        Value::Object(Rc::new(Box::new(o)))
    }

    /// `missing` for None.
    pub fn opt(v: Option<Value>) -> Value {
        v.unwrap_or(Value::Missing)
    }

    pub fn as_num(&self) -> Result<f64> {
        match self {
            Value::Num(n) => Ok(*n),
            _ => Err(Error::new("expected a number", 0)),
        }
    }

    /// A whole number no smaller than zero, for a count or a position.
    pub fn as_count(&self, what: &str) -> Result<usize> {
        match self {
            Value::Num(n) if *n >= 0.0 && n.fract() == 0.0 && *n < 9e15 => Ok(*n as usize),
            _ => Err(Error::new(format!("{what} must be a whole number, 0 or more"), 0)),
        }
    }

    pub fn as_bool(&self) -> Result<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => Err(Error::new("expected a bool", 0)),
        }
    }

    pub fn as_str(&self) -> Result<&str> {
        match self {
            Value::Str(s) => Ok(s.as_str()),
            _ => Err(Error::new("expected a string", 0)),
        }
    }

    /// The numbers of a num[] or a Col[num], copied out.
    pub fn to_nums(&self) -> Result<Vec<f64>> {
        match self {
            Value::List(l) => match &*l.borrow() {
                List::Nums(v) => Ok(v.clone()),
                List::Any(v) => v.iter().map(Value::as_num).collect(),
            },
            Value::Col(c) => match &**c {
                Col::Num(v) => Ok(v.to_vec()),
                _ => Err(Error::new("expected a column of numbers", 0)),
            },
            _ => Err(Error::new("expected a list of numbers", 0)),
        }
    }

    pub fn to_values(&self) -> Result<Vec<Value>> {
        match self {
            Value::List(l) => Ok(l.borrow().to_values()),
            _ => Err(Error::new("expected a list", 0)),
        }
    }

    /// The Rust half of an opaque value.
    pub fn downcast<T: 'static>(&self) -> Result<&T> {
        match self {
            Value::Object(o) => o.as_any().downcast_ref().ok_or_else(|| {
                Error::new(format!("a {} does not fit here", o.type_name()), 0)
            }),
            _ => Err(Error::new("expected a native value", 0)),
        }
    }
}

const _: () = assert!(std::mem::size_of::<Value>() == 16);
