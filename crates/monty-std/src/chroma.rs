//! Colour spaces, all of it written in monty.

use monty_vm::native::Package;

pub static PACKAGE: Package =
    Package { name: "chroma", source: include_str!("../packages/chroma.mt"), through: &[], natives: &[] };
