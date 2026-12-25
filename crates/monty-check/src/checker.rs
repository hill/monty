//! The checker.

use crate::loader::{Loader, Target};
use crate::types::{Name, Ty};
use crate::Checked;
use monty_syntax::ast::Stmt;
use std::path::PathBuf;
use std::rc::Rc;

/// A name in scope, and where it was declared.
#[derive(Debug, Clone)]
pub struct Binding {
    pub ty: Ty,
    pub line: u32,
    pub col: u32,
    pub end: u32,
}

/// Checks one file, or a session entry by entry. What an entry declares is
/// there for the next one, unless the entry had a mistake in it.
pub struct Checker {
    #[allow(dead_code)]
    path: Option<PathBuf>,
    #[allow(dead_code)]
    loader: Rc<Loader>,
}

type Exports = (Vec<(Name, Binding)>, Vec<(Name, Vec<Name>, Ty)>, Vec<(Name, Vec<Name>)>);

impl Checker {
    /// `path` is the file being checked, which `use` paths are relative to.
    pub fn new(path: Option<PathBuf>, loader: Rc<Loader>) -> Self {
        Checker { path, loader }
    }

    pub(crate) fn for_module(_key: Name, target: &Target, loader: Rc<Loader>) -> Self {
        let path = match target {
            Target::Path(p) => Some(p.clone()),
            Target::Shipped(_) => None,
        };
        Checker { path, loader }
    }

    pub fn check(&mut self, _stmts: &[Stmt]) -> Checked {
        Checked::default()
    }

    /// A type as a message would name it, so an alias keeps its name.
    pub fn pretty(&self, ty: &Ty) -> String {
        format!("{ty:?}")
    }

    pub(crate) fn exports(self) -> Exports {
        Default::default()
    }
}
