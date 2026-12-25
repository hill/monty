//! `foreign` blocks, and the pointers they deal in.

use crate::code::{ForeignCode, Globals};
use crate::machine::Machine;
use crate::value::Object;
use crate::{Error, Result};
use std::any::Any;
use std::rc::Rc;

/// An address, which monty can pass around and test for null.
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

impl Machine {
    pub(crate) fn foreign(&mut self, _module: &Rc<Globals>, code: &ForeignCode) -> Result<()> {
        Err(Error::new(format!("calling C in '{}' is not available in this build of monty", code.lib), 0))
    }
}
