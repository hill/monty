//! `sqlite` in a build without SQLite. The package still checks, so a program
//! that uses it is told at the line that opens a database.

use monty_vm::native::{Host, NativeFn, Package};
use monty_vm::{Error, Result, Value};

fn absent(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    Err(Error::new("sqlite does not run in a browser", 0))
}

pub static PACKAGE: Package = Package {
    name: "sqlite",
    source: include_str!("../packages/sqlite.mt"),
    through: &["open"],
    natives: &[
        ("version", absent as NativeFn),
        ("open", absent),
        ("memory", absent),
        ("close", absent),
        ("query", absent),
        ("one", absent),
        ("execute", absent),
        ("script", absent),
        ("_cursor", absent),
        ("_next", absent),
        ("insert", absent),
        ("insert_all", absent),
        ("count", absent),
        ("_schema", absent),
        ("transaction", absent),
        ("migrate", absent),
    ],
};
