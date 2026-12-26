//! Runtime values. Cloning one copies at most sixteen bytes.

use crate::builtins::Builtin;
use crate::code::Closure;
use crate::native::{Host, NativeFn};
use crate::trace::{spoil, Sym};
use crate::{Error, Result};
use monty_syntax::ast::BinOp;
use indexmap::{IndexMap, IndexSet};
use rustc_hash::FxBuildHasher;
use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub type Json = serde_json::Value;

/// The tag comes first, and everything up to `Dur` owns nothing, which is
/// what lets the machine overwrite a number without asking what it was.
#[derive(Clone)]
#[repr(u8)]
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
    /// A stream, module, layer, database handle or image. Anything the hot
    /// path never has to look inside.
    Object(Rc<Box<dyn Object>>),
    Fn(Rc<Closure>),
    Builtin(&'static Builtin),
    /// The box behind a variable that a closure captures and somebody
    /// assigns. Only registers hold one, never a program.
    Cell(Rc<RefCell<Value>>),
    /// No binding, as against a binding whose value is nil.
    Unset,
    /// A number of a function being recorded. See `trace`.
    Sym(Sym),
}

/// Immutable text that knows whether a character is a byte, so indexing a
/// genome is one load and not a scan.
pub struct Str {
    text: Box<str>,
    ascii: bool,
    offsets: OnceCell<Box<[usize]>>,
}

impl Str {
    pub fn new(text: impl Into<Box<str>>) -> Self {
        let text = text.into();
        Str { ascii: text.is_ascii(), text, offsets: OnceCell::new() }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_ascii(&self) -> bool {
        self.ascii
    }

    /// Length in characters.
    pub fn len(&self) -> usize {
        if self.ascii {
            self.text.len()
        } else {
            self.offsets.get().map_or_else(|| self.text.chars().count(), |v| v.len() - 1)
        }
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
        // Only indexed text needs a table. The last offset closes the final character.
        let offsets = self.offsets.get_or_init(|| {
            self.text.char_indices().map(|(i, _)| i).chain([self.text.len()]).collect()
        });
        &self.text[offsets[a]..offsets[b]]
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
#[non_exhaustive]
pub struct Shape {
    pub names: Vec<Rc<str>>,
}

impl Shape {
    /// The one shape with these names in this order. Field access caches a
    /// shape by address, so equal shapes have to be the same shape.
    pub fn new<S: AsRef<str>>(names: &[S]) -> Rc<Shape> {
        thread_local! {
            static SHAPES: RefCell<HashMap<Vec<Rc<str>>, Rc<Shape>>> = RefCell::new(HashMap::new());
        }
        let names: Vec<Rc<str>> = names.iter().map(|n| Rc::from(n.as_ref())).collect();
        SHAPES.with(|shapes| {
            let mut shapes = shapes.borrow_mut();
            if let Some(shape) = shapes.get(&names) {
                return shape.clone();
            }
            let shape = Rc::new(Shape { names: names.clone() });
            shapes.insert(names, shape.clone());
            shape
        })
    }

    /// The names that `wanted` has too, in the order they are in here. All of
    /// them when nothing says what is wanted.
    pub fn kept(self: &Rc<Shape>, wanted: Option<&Shape>) -> Rc<Shape> {
        match wanted {
            Some(w) if !w.names.is_empty() && *w.names != self.names => {
                let names: Vec<_> = self.names.iter().filter(|n| w.names.contains(n)).collect();
                Shape::new(&names)
            }
            _ => self.clone(),
        }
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
/// duration, a tuple of them, or an object that says what it hashes to.
#[derive(Clone)]
pub struct Key(pub Value);

impl Key {
    pub fn new(value: Value) -> Result<Key> {
        fn fits(v: &Value) -> bool {
            match v {
                Value::Num(_) | Value::Str(_) | Value::Bool(_) | Value::Dur(_) | Value::Missing => true,
                Value::Tuple(parts) => parts.iter().all(fits),
                Value::Object(o) => o.hash_key().is_some(),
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
            (Value::Object(a), Value::Object(b)) => a.equals(&***b),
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
            Value::Object(o) => o.hash_key().hash(state),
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

impl From<Vec<Value>> for Col {
    fn from(v: Vec<Value>) -> Self {
        match v.first() {
            Some(Value::Num(_)) if v.iter().all(|x| matches!(x, Value::Num(_))) => {
                Col::Num(Rc::new(v.iter().filter_map(|x| x.as_num().ok()).collect()))
            }
            Some(Value::Bool(_)) if v.iter().all(|x| matches!(x, Value::Bool(_))) => {
                Col::Bool(Rc::new(v.iter().map(|x| matches!(x, Value::Bool(true))).collect()))
            }
            Some(Value::Str(_)) if v.iter().all(|x| matches!(x, Value::Str(_))) => {
                let strs = v.into_iter().filter_map(|x| if let Value::Str(s) = x { Some(s) } else { None });
                Col::Str(Rc::new(strs.collect()))
            }
            _ => Col::Any(Rc::new(v)),
        }
    }
}

impl Col {
    pub fn len(&self) -> usize {
        match self {
            Col::Num(v) => v.len(),
            Col::Bool(v) => v.len(),
            Col::Str(v) => v.len(),
            Col::Any(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The value at a position already known to be inside.
    pub fn at(&self, i: usize) -> Value {
        match self {
            Col::Num(v) => Value::Num(v[i]),
            Col::Bool(v) => Value::Bool(v[i]),
            Col::Str(v) => Value::Str(v[i].clone()),
            Col::Any(v) => v[i].clone(),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Value> + '_ {
        (0..self.len()).map(|i| self.at(i))
    }

    /// Room for any kind of value, for a write the packed form cannot take.
    fn boxed(&mut self) -> &mut Vec<Value> {
        if !matches!(self, Col::Any(_)) {
            *self = Col::Any(Rc::new(self.iter().collect()));
        }
        let Col::Any(v) = self else { unreachable!("the buffer was just unpacked") };
        Rc::make_mut(v)
    }

    pub fn put(&mut self, i: usize, value: Value) {
        match (&mut *self, value) {
            (Col::Num(v), Value::Num(n)) => Rc::make_mut(v)[i] = n,
            (Col::Bool(v), Value::Bool(b)) => Rc::make_mut(v)[i] = b,
            (Col::Str(v), Value::Str(s)) => Rc::make_mut(v)[i] = s,
            (_, value) => self.boxed()[i] = value,
        }
    }

    pub fn push(&mut self, value: Value) {
        if self.is_empty() {
            *self = Col::from(vec![value]);
            return;
        }
        match (&mut *self, value) {
            (Col::Num(v), Value::Num(n)) => Rc::make_mut(v).push(n),
            (Col::Bool(v), Value::Bool(b)) => Rc::make_mut(v).push(b),
            (Col::Str(v), Value::Str(s)) => Rc::make_mut(v).push(s),
            (_, value) => self.boxed().push(value),
        }
    }

    pub fn range(&self, a: usize, b: usize) -> Col {
        match self {
            Col::Num(v) => Col::Num(Rc::new(v[a..b].to_vec())),
            Col::Bool(v) => Col::Bool(Rc::new(v[a..b].to_vec())),
            Col::Str(v) => Col::Str(Rc::new(v[a..b].to_vec())),
            Col::Any(v) => Col::from(v[a..b].to_vec()),
        }
    }

    pub fn gather(&self, spots: &[usize]) -> Col {
        match self {
            Col::Num(v) => Col::Num(Rc::new(spots.iter().map(|&i| v[i]).collect())),
            Col::Bool(v) => Col::Bool(Rc::new(spots.iter().map(|&i| v[i]).collect())),
            Col::Str(v) => Col::Str(Rc::new(spots.iter().map(|&i| v[i].clone()).collect())),
            // The rows left may all be there, and then they pack.
            Col::Any(v) => Col::from(spots.iter().map(|&i| v[i].clone()).collect::<Vec<_>>()),
        }
    }
}

impl Table {
    pub fn len(&self) -> usize {
        self.cols.first().map_or(0, Col::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Row `i` as a record of its own.
    pub fn row(&self, i: usize) -> Value {
        Value::record(&self.shape, self.cols.iter().map(|c| c.at(i)).collect())
    }

    pub fn each_col(&self, f: impl Fn(&Col) -> Col) -> Table {
        Table { shape: self.shape.clone(), cols: self.cols.iter().map(f).collect() }
    }
}

pub struct Table {
    pub shape: Rc<Shape>,
    /// One per name in the shape, all of one length.
    pub cols: Vec<Col>,
}

/// Paired samples. Two distributions made from one share its samples by
/// index, which is what keeps `d - d` exactly zero.
pub struct Dist {
    pub cache: DistCache,
    pub samples: DistSamples,
    /// Each observation that weights the samples, once, by identity.
    pub factors: Vec<(usize, Rc<Vec<f64>>)>,
    pub id: usize,
    pub label: Option<Rc<str>>,
    pub via: Option<Rc<str>>,
}

/// Each distribution has its own weights, even when two share their draws.
#[derive(Default)]
pub struct DistCache {
    pub(crate) cumulative: OnceCell<Vec<f64>>,
    pub(crate) quantiles: OnceCell<crate::Result<Vec<(f64, f64)>>>,
}

#[derive(Clone)]
pub enum DistSamples {
    Num(Rc<Vec<f64>>),
    Bool(Rc<Vec<bool>>),
    Any(Rc<Vec<Value>>),
    /// Not drawn yet. The first use draws, so a seeded program's numbers
    /// depend on the order it uses its distributions in.
    /// `Host::draw` gives one of the other three.
    Later(Rc<Later>),
}

pub struct Later {
    pub sampler: Sampler,
    pub done: OnceCell<DistSamples>,
}

pub enum Sampler {
    Gauss(f64, f64),
    Uniform(f64, f64),
    LogNormal(f64, f64),
    Bernoulli(f64),
    /// How many of some independent events happen, each with its own chance.
    Count(Vec<f64>),
    Choice(Vec<Value>),
    /// One of a package's families, with its parameters.
    Family(&'static dyn Family, Vec<f64>),
    /// A record of distributions as one distribution of records, or a list as
    /// one of lists. No shape is a list.
    Joint(Option<Rc<Shape>>, Vec<Value>),
    /// A value that is known.
    Same(Value),
}

/// A kind of distribution that a package brings, whose parameters are numbers.
pub trait Family: Sync {
    fn name(&self) -> &'static str;
    fn params(&self) -> &'static [&'static str];
    /// What each parameter has to satisfy.
    fn checks(&self) -> &'static [(usize, BinOp, f64)];
    fn draw(&self, p: &[f64], random: &mut dyn FnMut() -> f64) -> f64;
    fn log_density(&self, x: f64, p: &[f64]) -> f64;
    /// The slope of the log density along x, then along each parameter.
    fn slopes(&self, x: f64, p: &[f64], out: &mut [f64]);
    /// The ends of the range it can give, for these parameters.
    fn support(&self, p: &[f64]) -> (f64, f64);
    /// Whether it gives whole numbers only.
    fn counts(&self) -> bool;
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

    /// More than text, for a frontend that can draw.
    fn rich(&self) -> Option<crate::Rich> {
        None
    }

    /// How a record that keeps this object among its fields is best shown, for
    /// a result whose parts mean little apart.
    fn rich_holder(&self, _holder: &Record) -> Option<crate::Rich> {
        None
    }

    fn attr(&self, _name: &str) -> Option<Value> {
        None
    }

    fn method(&self, _host: &mut dyn Host, name: &str, _args: &[Value]) -> Result<Value> {
        Err(Error::new(format!("{} has no method '{name}'", self.present()), 0))
    }

    /// For an object that takes `[a:b]`, how many places it has.
    fn places(&self) -> Option<usize> {
        None
    }

    /// The part from `a` up to `b`, both inside `places`.
    fn part(&self, _a: usize, _b: usize) -> Option<Value> {
        None
    }

    /// Equality with another object. Identity is tried first.
    fn equals(&self, _other: &dyn Object) -> bool {
        false
    }

    /// For an object that may be a map key. Two that are equal have to give
    /// the same number, and neither may ever change.
    fn hash_key(&self) -> Option<u64> {
        None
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
            v => {
                if matches!(v, Value::Sym(_)) {
                    spoil();
                }
                Err(Error::new("expected a number", 0))
            }
        }
    }

    /// A whole number no smaller than zero, for a count or a position.
    pub fn as_count(&self, what: &str) -> Result<usize> {
        match self {
            Value::Num(n) if *n >= 0.0 && n.fract() == 0.0 && *n < 9e15 => Ok(*n as usize),
            Value::Sym(_) => crate::trace::untraceable(),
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
                Col::Any(v) => v.iter().map(Value::as_num).collect(),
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

impl Sampler {
    /// `n` samples from a source of numbers in [0, 1).
    pub fn draw(&self, n: usize, random: &mut dyn FnMut() -> f64) -> DistSamples {
        let mut normal = |mu: f64, sigma: f64| {
            let angle = random() * std::f64::consts::TAU;
            mu + sigma * angle.cos() * (-2.0 * (1.0 - random()).ln()).sqrt()
        };
        match *self {
            Sampler::Gauss(mu, sigma) => DistSamples::Num(Rc::new((0..n).map(|_| normal(mu, sigma)).collect())),
            Sampler::LogNormal(mu, sigma) => {
                DistSamples::Num(Rc::new((0..n).map(|_| normal(mu, sigma).exp()).collect()))
            }
            Sampler::Uniform(a, b) => DistSamples::Num(Rc::new((0..n).map(|_| a + (b - a) * random()).collect())),
            Sampler::Bernoulli(p) => DistSamples::Bool(Rc::new((0..n).map(|_| random() < p).collect())),
            Sampler::Count(ref chances) => {
                let once = |_| chances.iter().filter(|p| random() < **p).count() as f64;
                DistSamples::Num(Rc::new((0..n).map(once).collect()))
            }
            Sampler::Same(ref v) => DistSamples::from(vec![v.clone(); n]),
            Sampler::Family(f, ref p) => DistSamples::Num(Rc::new((0..n).map(|_| f.draw(p, random)).collect())),
            Sampler::Joint(ref shape, ref parts) => {
                let parts: Vec<Vec<Value>> = parts.iter().map(|v| part(v, n, random)).collect();
                DistSamples::Any(Rc::new((0..n).map(|i| joined(shape.as_ref(), &parts, i)).collect()))
            }
            Sampler::Choice(ref options) => {
                let size = options.len();
                let pick = |_| options[((random() * size as f64) as usize).min(size - 1)].clone();
                DistSamples::from((0..n).map(pick).collect::<Vec<_>>())
            }
        }
    }
}

/// The samples of one part of a joint distribution. A part may be known.
fn part(v: &Value, n: usize, random: &mut dyn FnMut() -> f64) -> Vec<Value> {
    let Value::Dist(d) = v else { return vec![v.clone(); n] };
    match &d.samples {
        DistSamples::Later(l) => l.done.get_or_init(|| l.sampler.draw(n, random)).to_values(),
        drawn => drawn.to_values(),
    }
}

/// Sample `i` of a joint distribution, out of the samples of its parts.
pub(crate) fn joined(shape: Option<&Rc<Shape>>, parts: &[Vec<Value>], i: usize) -> Value {
    let one = parts.iter().map(|p| p[i].clone()).collect();
    match shape {
        Some(shape) => Value::record(shape, one),
        None => Value::list(one),
    }
}

impl DistSamples {
    pub fn to_values(&self) -> Vec<Value> {
        match self {
            DistSamples::Num(v) => v.iter().map(|x| Value::Num(*x)).collect(),
            DistSamples::Bool(v) => v.iter().map(|x| Value::Bool(*x)).collect(),
            DistSamples::Any(v) => v.to_vec(),
            DistSamples::Later(l) => l.done.get().map_or_else(Vec::new, DistSamples::to_values),
        }
    }
}

impl From<Vec<Value>> for DistSamples {
    fn from(v: Vec<Value>) -> Self {
        match Col::from(v) {
            Col::Num(v) => DistSamples::Num(v),
            Col::Bool(v) => DistSamples::Bool(v),
            Col::Str(v) => DistSamples::Any(Rc::new(v.iter().cloned().map(Value::Str).collect())),
            Col::Any(v) => DistSamples::Any(v),
        }
    }
}
