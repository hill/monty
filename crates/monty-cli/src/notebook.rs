//! Notebooks: an ordinary file whose marker comments split it into cells.

pub mod analysis;
pub mod book;
pub mod bundle;
pub mod document;
pub mod export;
pub mod graph;
pub mod html;
pub mod run;
pub mod server;
pub mod typst;

use crate::interrupt;
use crate::out::{complain, reason, say};
use book::Book;
use run::{Runner, Shared};
use server::{browse, Server};
use std::path::Path;

/// `monty notebook`
pub fn serve(path: &str, port: u16, show: bool) -> i32 {
    interrupt::keep_running();
    let book = match Book::open(Path::new(path)) {
        Ok(book) => book,
        Err(e) => {
            complain!("error: cannot read '{path}': {e}");
            return 1;
        }
    };
    let (shared, jobs) = Shared::new(book);
    let server = match Server::start(shared.clone(), port) {
        Ok(server) => server,
        Err(e) => {
            complain!("error: cannot listen on port {port}: {}", reason(&e));
            return 1;
        }
    };
    say!("monty notebook: {}", server.page());
    if show {
        browse(&server.page());
    }
    Runner::new(shared).serve(&jobs, || true);
    0
}
