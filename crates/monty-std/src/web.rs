//! `web` is monty all the way down to its sockets.

use monty_vm::native::Package;

pub static PACKAGE: Package = Package { name: "web", source: include_str!("../packages/web.mt"), through: &[], natives: &[] };
