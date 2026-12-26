//! An interrupt reaches every program in the process, so this one runs alone.

use monty_vm::{Program, Stop};
use std::time::Duration;

#[test]
fn an_interrupt_stops_a_loop_and_the_session_goes_on() {
    let mut p = Program::new(None, monty_std::PACKAGES);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(100));
        monty_vm::interrupt();
    });
    assert!(matches!(p.run("let n = 0\nwhile true { n = n + 1 }"), Err(Stop::Interrupted)));
    assert_eq!(p.run("n > 0").ok().flatten().map(|v| p.present(&v)).as_deref(), Some("true"));
}
