//! Values, and the machine that runs a checked program.

// A browser build leaves the callers of some helpers out.
#![cfg_attr(not(feature = "native"), allow(dead_code))]
// `!(x > 0.0)` refuses NaN as well as what is too small, and `x <= 0.0` would
// let it through.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod average;
mod builtins;
mod code;
mod compile;
mod convert;
mod cycle;
mod dist;
#[cfg_attr(not(feature = "native"), path = "foreign_absent.rs")]
mod foreign;
#[cfg_attr(not(feature = "native"), path = "browser.rs")]
mod host;
mod json;
mod machine;
mod media;
mod memfs;
mod methods;
mod module;
pub mod native;
mod ops;
mod present;
mod program;
mod rich;
mod rng;
mod service;
mod stream;
mod sym;
pub mod text;
pub mod trace;
mod types;
pub mod value;
#[cfg(debug_assertions)]
mod verify;

/// The files a package opens for itself.
#[cfg(feature = "native")]
pub mod disk {
    pub use std::fs::{create_dir_all, metadata, write, File};
}
pub use host::{Cut, Socket, Wire};
#[cfg(not(feature = "native"))]
pub use host::{disk, embed, random, Outside};
pub use machine::{check_interrupt, interrupt, Machine};
pub use media::{
    abandon, encoded, installed, media, picture, pixels, reachable, runtime, stills, Encoded, Event, Evidence, Kind, Media, Pixels, Status, Word, SCRIPT,
};
pub use program::{Cases, Program, Snapshot, Stop, Test};
pub use rich::{Cell, Dist, Domain, Image, Medium, Player, Region, Rich, Shown, Slider, Span, Summary, Table};
pub use stream::Stream;

pub use monty_syntax::{Error, Result};
pub use value::Value;
