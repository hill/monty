//! Resolved types. A type doubles as the validator that `as` runs.

use monty_syntax::ast::{Expr, Lit};
use std::rc::Rc;

pub type Ty = Rc<Type>;
pub type Name = Rc<str>;

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Num,
    /// A number with a unit, `num[m/s]`. The unit is a claim the checker keeps,
    /// and nothing in a finished `Checked` holds one.
    Quantity(Vec<(Unit, i32)>),
    Str,
    Bool,
    Dur,
    Nil,
    /// The type of `missing` alone.
    Missing,
    View,
    Json,
    /// A handle with no structure the language can see. The media types are
    /// these, and so is a package's `native type`, whose name carries its
    /// module's key as in `std:sqlite::Db` so two packages may each have a Db.
    Opaque(Name),
    List(Ty),
    Stream(Ty),
    Map(Ty, Ty),
    Set(Ty),
    Tuple(Vec<Ty>),
    Dist(Ty),
    Opt(Ty),
    /// One typed buffer per field of a record type.
    Table(Ty),
    /// One of those buffers. Its operators are elementwise.
    Col(Ty),
    Fn(FnType),
    Record(RecordType),
    Lit(Lit),
    /// A choice of literals, all of one kind.
    Union(Vec<Lit>),
    Refined(Rc<Refinement>),
    /// A declared type parameter, opaque inside its function's body.
    Param(Name, bool),
    /// A unification variable.
    Var(u32),
    Module(Rc<ModuleType>),
    Service(Rc<ServiceType>),
    /// A layer ready to provide. A layer with parameters is a `Fn` giving one.
    Layer(Rc<ServiceType>),
}

/// One factor of a unit, which carries a power that is never 0.
#[derive(Debug, Clone, PartialEq)]
pub enum Unit {
    Name(Name),
    /// A type parameter or a variable, standing for a whole unit.
    Open(Ty),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnType {
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub tyvars: Vec<Name>,
    /// The type parameters that need an order.
    pub ordered: Vec<Name>,
    /// The type parameters that stand for one written-out string.
    pub written: Vec<Name>,
    pub meta: FnMeta,
    /// Services the function reaches, sorted by name.
    pub needs: Vec<Name>,
}

/// What a call site and a hover need. Two function types with the same shape
/// are the same type whatever the parameters are called.
#[derive(Debug, Clone, Default)]
pub struct FnMeta {
    pub names: Vec<Name>,
    /// None when every parameter is required.
    pub required: Option<usize>,
}

impl PartialEq for FnMeta {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: Name,
    pub ty: Ty,
    pub default: Option<Lit>,
}

/// Fields in the order they were written, which is a table's column order.
/// Equality ignores that order.
#[derive(Debug, Clone)]
pub struct RecordType {
    pub fields: Vec<Field>,
}

impl RecordType {
    pub fn get(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| &*f.name == name)
    }
}

impl PartialEq for RecordType {
    fn eq(&self, other: &Self) -> bool {
        self.fields.len() == other.fields.len()
            && self.fields.iter().all(|f| {
                other.get(&f.name).is_some_and(|g| g.ty == f.ty && g.default == f.default)
            })
    }
}

/// A base type narrowed by a predicate over `it` and its sibling fields.
#[derive(Debug, Clone)]
pub struct Refinement {
    pub base: Ty,
    pub pred: Rc<Expr>,
}

/// Compared by identity, since two predicates have no useful equality.
impl PartialEq for Refinement {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.pred, &other.pred)
    }
}

#[derive(Debug, PartialEq)]
pub struct ModuleType {
    /// The module's key. What a derive wrote has the identity of the type or
    /// service it is reached through, as in `std:shop::Order`.
    pub name: Name,
    pub values: Vec<(Name, Ty)>,
}

#[derive(Debug, PartialEq)]
pub struct ServiceType {
    /// The service's identity. A module's own carries the module's key, as in
    /// `std:bank::Rates`. One from the program or the prelude is its bare name.
    pub name: Name,
    pub ops: Vec<(Name, Ty)>,
}
