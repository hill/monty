//! The calendar, all of it written in monty.

use monty_vm::native::Package;

pub static PACKAGE: Package =
    Package { name: "date", source: include_str!("../packages/date.mt"), through: &[], natives: &[] };
