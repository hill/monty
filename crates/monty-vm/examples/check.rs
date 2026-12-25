//! Runs a file's tests, and says which fail.

use monty_vm::{Cases, Program};

fn main() {
    for path in std::env::args().skip(1) {
        let source = std::fs::read_to_string(&path).expect("a readable file");
        let mut program = Program::new(Some(path.clone().into()), monty_std::PACKAGES);
        let tests = match program.load_tests(&source) {
            Ok(tests) => tests,
            Err(stop) => {
                println!("{path}: {stop}");
                continue;
            }
        };
        let (mut passed, mut failed) = (0, 0);
        for test in &tests {
            program.seed(1);
            let cases = match program.cases(test) {
                Ok(Cases::One) => vec![None],
                Ok(Cases::Each(cases) | Cases::Drawn(cases)) => cases.into_iter().map(Some).collect(),
                Err(stop) => {
                    println!("{path}: {}: {stop}", test.name);
                    failed += 1;
                    continue;
                }
            };
            for case in cases {
                match program.captured(|p| p.test(test, case.as_ref())).0 {
                    Ok(()) => passed += 1,
                    Err(stop) => {
                        println!("{path}: {}: {stop}", test.name);
                        failed += 1;
                    }
                }
            }
        }
        println!("{path}: {passed} passed, {failed} failed");
    }
}
