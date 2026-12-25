//! Running a `where` predicate. A constraint is pure and reads only `it` and
//! its sibling fields, so this small evaluator is the whole of what it needs.

use crate::types::{Name, Refinement, Ty};
use monty_syntax::ast::{Expr, Lit};
use monty_syntax::Error;
use std::rc::Rc;

/// A value a predicate can see.
#[derive(Debug, Clone, PartialEq)]
pub enum Const {
    Missing,
    Num(f64),
    /// Seconds.
    Dur(f64),
    Bool(bool),
    Str(Rc<str>),
    List(Rc<Vec<Const>>),
    Tuple(Rc<Vec<Const>>),
    Record(Rc<Vec<(Name, Const)>>),
}

impl From<&Lit> for Const {
    fn from(lit: &Lit) -> Self {
        match lit {
            Lit::Num(n) => Const::Num(*n),
            Lit::Dur(n) => Const::Dur(*n),
            Lit::Bool(b) => Const::Bool(*b),
            Lit::Str(s) => Const::Str(s.as_str().into()),
        }
    }
}

/// Evaluates a predicate. `scope` answers `it` and the sibling fields, and is
/// asked only for the names the predicate mentions, so a caller can convert
/// its values on demand.
pub fn eval(_pred: &Expr, _scope: &dyn Fn(&str) -> Option<Const>) -> Result<Const, Error> {
    Err(Error::new("predicates do not run yet", 0))
}

/// A constraint as its author would say it. With a field's name, `it >= 0`
/// reads `total >= 0`.
pub fn label(_refinement: &Refinement, _field: Option<&str>) -> String {
    String::new()
}

/// Why a literal does not fit a type, or None when it does. A constraint that
/// needs a sibling to judge it passes here and is judged at run time.
pub fn literal_misfit(_value: &Const, _ty: &Ty) -> Option<String> {
    None
}
