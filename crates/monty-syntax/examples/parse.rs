//! Parses each file named and prints the first error in any that fails.

fn main() {
    let mut failed = false;
    for path in std::env::args().skip(1) {
        let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        if let Err(e) = monty_syntax::parse(&source) {
            failed = true;
            println!("{path}: {e}");
        }
    }
    std::process::exit(failed as i32);
}
