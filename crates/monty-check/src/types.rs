//! Resolved types. A type doubles as the validator that `as` runs.

use crate::algebra::erase;
use crate::print;
use monty_syntax::ast::{Expr, Lit};
use std::cell::{OnceCell, RefCell};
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
    /// A declared type that holds itself, and its type arguments. See `Knot`.
    Rec(Rc<Knot>, Vec<Ty>),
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
    /// The type parameters that stand for a list or a column of numbers.
    pub nums: Vec<Name>,
    /// The type parameters that stand for a number, or a distribution or a
    /// column of them.
    pub numeric: Vec<Name>,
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

/// Two constraints are the same when they read the same.
impl PartialEq for Refinement {
    fn eq(&self, other: &Self) -> bool {
        let same = || print::expr(&self.pred) == print::expr(&other.pred);
        self.base == other.base && (Rc::ptr_eq(&self.pred, &other.pred) || same())
    }
}

/// The declaration behind a type that holds itself, which no finite tree of
/// types can spell out. Its body mentions it by name, and `algebra::open`
/// steps in one level at a time. The body holds the knot in turn, so a knot is
/// never freed.
pub struct Knot {
    pub name: Name,
    pub vars: Vec<Name>,
    body: RefCell<Option<Ty>>,
    bare: OnceCell<Rc<Knot>>,
}

impl Knot {
    pub fn new(name: Name, vars: Vec<Name>) -> Rc<Self> {
        Rc::new(Knot { name, vars, body: RefCell::default(), bare: OnceCell::new() })
    }

    /// None until the declaration is read, and for good when it is refused.
    pub fn body(&self) -> Option<Ty> {
        self.body.borrow().clone()
    }

    pub fn tie(&self, body: Ty) {
        *self.body.borrow_mut() = Some(body);
    }

    /// The same declaration with every unit taken off.
    pub fn erased(&self) -> Rc<Knot> {
        if let Some(bare) = self.bare.get() {
            return bare.clone();
        }
        let bare = Knot::new(self.name.clone(), self.vars.clone());
        // Kept before the body is walked, because the body leads back here.
        let _ = self.bare.set(bare.clone());
        let _ = bare.bare.set(bare.clone());
        if let Some(body) = self.body() {
            bare.tie(erase(&body));
        }
        bare
    }
}

/// Two declarations are never the same one, however alike they look.
impl PartialEq for Knot {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Knot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Knot({})", self.name)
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
