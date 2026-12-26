//! `foreign` blocks in a build with no C to call.

use crate::code::{CallSite, ForeignCode, Globals};
use crate::machine::Machine;
use crate::value::Object;
use crate::{Error, Result, Value};
use monty_syntax::ast::ForeignDecl;
use std::any::Any;
use std::rc::Rc;

/// An address, which nothing here can follow.
pub struct Pointer(pub usize);

impl Object for Pointer {
    fn type_name(&self) -> &str {
        "ptr"
    }

    fn present(&self) -> String {
        if self.0 == 0 { "<ptr null>".into() } else { format!("<ptr {:#x}>", self.0) }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Pointer>().is_some_and(|p| p.0 == self.0)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Somewhere for a C function to write, which stays empty.
#[derive(Default)]
pub struct Slot;

impl Slot {
    pub fn pointer(&self) -> Value {
        Value::object(Pointer(0))
    }

    pub fn text(&self) -> Result<Value> {
        Ok(Value::Missing)
    }
}

impl Object for Slot {
    fn type_name(&self) -> &str {
        "cell"
    }

    fn present(&self) -> String {
        "<cell 0x0>".into()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// No value of either is ever made.
pub enum Function {}
pub(crate) enum Trampoline {}

impl Object for Function {
    fn type_name(&self) -> &str {
        match *self {}
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Machine {
    pub(crate) fn foreign(&mut self, _: &Rc<Globals>, code: &ForeignCode) -> Result<()> {
        let line = code.decls.iter().find_map(|d| if let ForeignDecl::Fn { pos, .. } = d { Some(pos.line) } else { None });
        Err(Error::new(format!("a browser cannot load the library {}", code.lib), line.unwrap_or(0)))
    }

    pub(crate) fn call_foreign(&mut self, f: &Function, _: &[Value], _: Option<&CallSite>) -> Result<Value> {
        match *f {}
    }
}
