//! An interrupt is for the whole process, so any program another test runs
//! could take it. This test has a process to itself.

use monty_vm::{Program, Stop, Value};
use std::time::Duration;

#[test]
fn an_interrupt_stops_a_loop_and_the_session_goes_on() {
    let mut p = Program::new(None, monty_std::PACKAGES);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(100));
        monty_vm::interrupt();
    });
    assert!(matches!(p.run("let n = 0\nwhile true { n = n + 1 }"), Err(Stop::Interrupted)));
    let after = p.run("n > 0").map_err(|stop| stop.to_string());
    assert!(matches!(after, Ok(Some(Value::Bool(true)))), "{:?}", after.err());
}
