//! The packages that ship inside the binary. Each is a monty source file
//! under `packages/` and a Rust module holding its native half.

use monty_vm::native::Package;

pub static PACKAGES: &[&Package] = &[];
