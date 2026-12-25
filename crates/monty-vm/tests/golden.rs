//! Whole programs, compared with what they print.

use monty_vm::Program;
use std::path::{Path, PathBuf};

/// Models, sound and video, which this machine has none of.
const OUT_OF_SCOPE: &[&str] = &["media"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output(path: &Path) -> String {
    let source = std::fs::read_to_string(path).expect("a readable program");
    let mut program = Program::new(Some(path.into()), monty_std::PACKAGES);
    let (done, mut out) = program.captured(|p| p.run(&source));
    match done {
        Ok(Some(v)) => out.push_str(&(program.present(&v) + "\n")),
        Ok(None) => {}
        Err(stop) => out.push_str(&format!("{stop}\n")),
    }
    out
}

#[test]
fn golden() {
    let dir = root().join("tests/golden");
    let mut wrong = vec![];
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(dir).expect("the golden folder").flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "mt")) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if OUT_OF_SCOPE.contains(&&*name) {
            continue;
        }
        let want = std::fs::read_to_string(path.with_extension("out")).expect("what it prints");
        let got = output(path);
        if want.trim_end() != got.trim_end() {
            wrong.push(format!("---- {name}\nwanted:\n{want}\ngot:\n{got}"));
        }
    }
    assert!(wrong.is_empty(), "{} programs differ\n{}", wrong.len(), wrong.join("\n"));
}
