//! The notebook's own markup, so that a value looks the same in both. What is
//! not a value's (its prose, its server) goes unused here.
#![allow(dead_code)]

#[path = "../../monty-cli/src/notebook/bundle.rs"]
pub mod bundle;
#[path = "../../monty-cli/src/notebook/html.rs"]
pub mod html;

pub mod book {
    pub enum Output {
        Printed(String),
        Value(monty_vm::Shown),
    }
}

pub mod document {
    pub fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}

pub mod typst {
    pub fn svg(_: &str, _: bool) -> Option<String> {
        None
    }
}
