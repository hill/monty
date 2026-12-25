//! `foreign` blocks.

use crate::code::{ForeignCode, Globals};
use crate::machine::Machine;
use crate::{Error, Result};
use std::rc::Rc;

impl Machine {
    pub(crate) fn foreign(&mut self, _module: &Rc<Globals>, code: &ForeignCode) -> Result<()> {
        Err(Error::new(format!("calling C in '{}' is not available in this build of monty", code.lib), 0))
    }
}
