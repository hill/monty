//! The packages that ship inside the binary. Each is a monty source file
//! under `packages/` and a Rust module holding its native half.

// A browser build leaves the callers of some helpers out, and has no connection
// for the code that would use one to reach.
#![cfg_attr(not(feature = "native"), allow(dead_code, unreachable_code, unused_mut, unused_variables))]
// `!(x > 0.0)` refuses NaN as well as what is too small, and `x <= 0.0` would
// let it through.
#![allow(clippy::neg_cmp_op_on_partial_ord)]
// A published constant is written with the digits it was published with, so it
// can be checked against the paper.
#![allow(clippy::excessive_precision)]
// A formula over the rows and columns of a matrix reads as it does on paper
// when it is written with indexes.
#![allow(clippy::needless_range_loop)]
// A native takes its arguments as a slice, and a test that calls one reads best
// with the values written out in it.
#![cfg_attr(test, allow(clippy::cloned_ref_to_slice_refs))]

pub mod bio;
mod cause;
mod chroma;
pub mod csv;
mod date;
mod families;
pub mod fit;
mod flags;
pub mod http;
pub mod imaging;
pub mod infer;
mod kernel;
mod likelihood;
pub mod linalg;
pub mod math;
pub mod plot;
pub mod robot;
pub mod solve;
#[cfg_attr(not(feature = "native"), path = "sqlite_absent.rs")]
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
    &date::PACKAGE,
    &bio::PACKAGE,
    &sys::PACKAGE,
    &web::PACKAGE,
    &chroma::PACKAGE,
    &robot::PACKAGE,
    &imaging::PACKAGE,
];
