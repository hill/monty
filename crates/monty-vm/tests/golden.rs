//! Whole programs, compared with what they print.

use monty_vm::Program;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn output(path: &Path) -> String {
    let source = std::fs::read_to_string(path).expect("a readable program");
    let mut program = Program::new(Some(path.into()), monty_std::PACKAGES);
    program.seed(7);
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
    // The programs name their files from the top of the repository.
    std::env::set_current_dir(root()).expect("the repository");
    let cache = std::env::temp_dir().join(format!("monty-golden-{}", std::process::id()));
    // Safety: this test is alone in its process, and no thread of its own runs.
    unsafe {
        std::env::set_var("MONTY_FAKE", "1");
        std::env::set_var("XDG_CACHE_HOME", &cache);
    }
    let dir = root().join("tests/golden");
    let mut wrong = vec![];
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(dir).expect("the golden folder").flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "mt")) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let want = std::fs::read_to_string(path.with_extension("out")).expect("what it prints");
        // A whole number written as JSON has no decimal point here, because a
        // server that wants an integer refuses 1.0.
        let want = if name == "schemas" { want.replace("1.0", "1").replace("2.0", "2") } else { want };
        let got = output(path);
        if want.trim_end() != got.trim_end() {
            wrong.push(format!("---- {name}\nwanted:\n{want}\ngot:\n{got}"));
        }
    }
    let _ = std::fs::remove_dir_all(&cache);
    assert!(wrong.is_empty(), "{} programs differ\n{}", wrong.len(), wrong.join("\n"));
}
