//! Types, names and effects. Turns a syntax tree into the facts the compiler
//! needs and the mistakes a reader has to fix.

pub mod algebra;
mod annotate;
mod beside;
pub mod builtins;
mod calls;
pub mod checker;
mod effects;
mod evidence;
mod exhaustive;
mod expr;
pub mod loader;
mod narrow;
pub mod nearest;
mod patterns;
pub mod pred;
pub mod print;
mod recursion;
pub mod services;
mod shares;
mod spelling;
pub mod signatures;
pub mod types;
mod writes;

pub use calls::{changes, own_name};
pub use checker::{Binding, Checker, Snapshot};
pub use loader::{LoadError, Loader, Module, Target};
pub use types::{Name, Ty, Type};

use monty_syntax::ast::{NodeId, Pos};
use rustc_hash::FxHashMap;

/// Everything the checker learned about one parse. The ids belong to that
/// parse alone, so a module and the file that uses it each have their own.
#[derive(Debug, Clone, Default)]
pub struct Checked {
    /// Every expression. A `Type::Var` left in here is a type nothing pinned
    /// down, and the value can be anything.
    ///
    /// The name of a service can mean two things. In `Users.get` it has a
    /// `Type::Service`, and in `Users.handle`, which a derive wrote, it has a
    /// `Type::Module`. See `Callee`.
    pub types: FxHashMap<NodeId, Ty>,
    /// The resolved type of each `as`, and of the schema a call such as
    /// `photo.ask(Receipt)` names, under the id of that call.
    pub targets: FxHashMap<NodeId, Ty>,
    /// What each `Call` and `Method` means.
    pub calls: FxHashMap<NodeId, Callee>,
    /// Json values an annotated `let` converts, and the type they become.
    pub coercions: FxHashMap<NodeId, Ty>,
    /// Record literals that make something other than what is written.
    pub built: FxHashMap<NodeId, Built>,
    /// The key of the module each `use` path found. See `Loader::module`.
    pub uses: FxHashMap<String, Name>,
    /// The host services the top level reaches with nothing provided for them,
    /// sorted by name.
    pub reached: Vec<Name>,
    pub diags: Vec<Diag>,
    /// Conditions whose evidence shares no draws with the prior.
    pub disconnected: Vec<Pos>,
    pub holes: Vec<HoleFact>,
    pub occs: Vec<Occ>,
    /// Every name at the top level, its type and the services it reaches,
    /// sorted by name. They are here for a program with mistakes too, whose
    /// names the checker itself forgets.
    pub names: Vec<(Name, Ty, Vec<Name>)>,
}

/// What a record literal makes where the type it is wanted at says more.
#[derive(Debug, Clone, PartialEq)]
pub enum Built {
    /// A record with these fields as well, at their defaults.
    Filled(Vec<(Name, monty_syntax::ast::Lit)>),
    /// A Map whose keys are the names.
    Map,
    /// One distribution of records, out of a distribution for each field.
    Joint,
}

/// `StmtKind::Module` needs no form of its own. Compile its body as nested code
/// that builds a module value of its public names, and keep that value under
/// the declaration's name. `Order.insert(db, row)` is then a `Value` call on
/// it, `Users.handle` alone is an attribute of it, and `shop.Order.insert`
/// finds it among the values `shop` exports.
///
/// A service's name holds the service as well. The type of the receiver in
/// `Checked::types` says which one is meant, `Type::Service` or
/// `Type::Module`, both for `Users` and for `shop.Users`.
///
/// A function above the declaration may call into the module, so the name has
/// to be looked up when the call runs.
#[derive(Debug, Clone, PartialEq)]
pub enum Callee {
    /// Call whatever the callee evaluates to. On a `Method`, that is the field
    /// of that name on the receiver, which is how a module's functions and a
    /// record's function fields are called.
    Value,
    Builtin(&'static str),
    /// A method of a core type.
    Method(&'static str),
    /// A package function called as a method. The receiver is its first
    /// argument. An empty module is the one being checked.
    Function { module: Name, name: Name },
    /// An operation of a service, by the service's identity. See
    /// `types::ServiceType`.
    Op { service: Name, op: Name },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub line: u32,
    pub col: u32,
    pub end: u32,
    pub message: String,
    pub hint: Option<String>,
    /// An import cycle. Every module on the way out passes it on as it is,
    /// since each wrapper would bury the one line that matters.
    pub cycle: bool,
}

/// What the checker knew at a `?`.
#[derive(Debug, Clone)]
pub struct HoleFact {
    pub id: NodeId,
    pub pos: Pos,
    pub required: Ty,
    /// Every name in scope, outermost first.
    pub scope: Vec<(Name, Ty)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OccKind {
    Value,
    Type,
}

/// One mention of a name, for hover and go-to-definition.
#[derive(Debug, Clone)]
pub struct Occ {
    pub line: u32,
    pub col: u32,
    pub end: u32,
    pub name: Name,
    pub ty: Ty,
    pub def_line: u32,
    pub def_col: u32,
    pub def_end: u32,
    pub kind: OccKind,
}
