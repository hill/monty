//! The packages that ship inside the binary. Each is a monty source file
//! under `packages/` and a Rust module holding its native half.

pub mod bio;
mod chroma;
pub mod csv;
mod families;
pub mod fit;
mod flags;
pub mod http;
mod cause;
pub mod infer;
mod kernel;
mod likelihood;
pub mod linalg;
pub mod math;
pub mod plot;
pub mod robot;
pub mod solve;
pub mod sqlite;
pub mod stats;
pub mod sys;
pub mod web;
mod wire;

use monty_vm::native::Package;

pub static PACKAGES: &[&Package] = &[
    &math::PACKAGE,
    &stats::PACKAGE,
    &linalg::PACKAGE,
    &solve::PACKAGE,
    &cause::PACKAGE,
    &fit::PACKAGE,
    &infer::PACKAGE,
    &plot::PACKAGE,
    &http::PACKAGE,
    &sqlite::PACKAGE,
    &csv::PACKAGE,
    &bio::PACKAGE,
    &sys::PACKAGE,
    &web::PACKAGE,
    &chroma::PACKAGE,
    &robot::PACKAGE,
];
