//! The packages that ship inside the binary. Each is a monty source file
//! under `packages/` and a Rust module holding its native half.

// A browser build leaves the callers of some helpers out.
#![cfg_attr(not(feature = "native"), allow(dead_code))]

pub mod bio;
mod chroma;
pub mod csv;
mod flags;
pub mod http;
pub mod imaging;
pub mod linalg;
pub mod math;
pub mod plot;
pub mod robot;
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
    &plot::PACKAGE,
    &http::PACKAGE,
    &sqlite::PACKAGE,
    &csv::PACKAGE,
    &bio::PACKAGE,
    &sys::PACKAGE,
    &web::PACKAGE,
    &chroma::PACKAGE,
    &robot::PACKAGE,
    &imaging::PACKAGE,
];
