//! Runs one file and prints what the command line would.

use monty_vm::Program;

fn main() {
    let path = std::env::args().nth(1).expect("a file to run");
    let source = std::fs::read_to_string(&path).expect("a readable file");
    let mut program = Program::new(Some(path.into()), monty_std::PACKAGES);
    let done = program.run(&source);
    match done {
        Ok(Some(v)) => println!("{}", program.present(&v)),
        Ok(None) => {}
        Err(stop) => println!("{stop}"),
    }
}
