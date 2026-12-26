//! Values, and the machine that runs a checked program.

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
mod foreign;
mod host;
mod json;
mod machine;
mod media;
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

pub use host::{Cut, Socket, Wire};
pub use machine::{check_interrupt, interrupt, Machine};
pub use media::{
    abandon, encoded, installed, media, picture, pixels, reachable, runtime, stills, Encoded, Event, Evidence, Kind, Media, Pixels, Status, Word, SCRIPT,
};
pub use program::{Cases, Program, Snapshot, Stop, Test};
pub use rich::{Cell, Dist, Domain, Image, Medium, Player, Region, Rich, Shown, Slider, Span, Summary, Table};
pub use stream::Stream;

pub use monty_syntax::{Error, Result};
pub use value::Value;
