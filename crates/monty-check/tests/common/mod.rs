//! Running the checker the way every test here does.
#![allow(dead_code)]

use monty_check::{Checked, Checker, Loader};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn programs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs")
}

/// The shipped packages, and the robot package the unit rules came from.
pub fn loader() -> Rc<Loader> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, path: PathBuf| {
        if let (Ok(text), false) = (std::fs::read_to_string(path), found.iter().any(|(n, _)| n == name)) {
            found.push((name.into(), text));
        }
    };
    for entry in std::fs::read_dir(root().join("crates/monty-std/packages")).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        add(&name, path);
    }
    for name in ["sys", "math", "web", "chroma"] {
        add(name, root().join(format!("{name}/{name}.mt")));
    }
    add("robot", programs().join("robot_package.mt"));
    Loader::new(found.iter().map(|(n, s)| (n.as_str(), s.as_str())))
}

pub fn check_with(loader: Rc<Loader>, path: Option<PathBuf>, source: &str) -> (Checked, Checker) {
    let tree = monty_derive::parse(source).unwrap_or_else(|e| panic!("{e:?} in\n{source}"));
    let mut checker = Checker::new(path, loader);
    let out = checker.check(&tree);
    (out, checker)
}

pub fn check(source: &str) -> (Checked, Checker) {
    check_with(loader(), None, source)
}

/// The mistakes as a terminal shows them.
pub fn render(out: &Checked) -> String {
    let mut text = String::new();
    for d in &out.diags {
        text += &format!("error (line {}, col {}): {}\n", d.line, d.col, d.message);
        if let Some(hint) = &d.hint {
            text += &format!("  try: {hint}\n");
        }
    }
    text
}

pub fn errors(source: &str) -> Vec<String> {
    check(source).0.diags.into_iter().map(|d| d.message).collect()
}

/// The type of a name at the top level, as a message would write it.
pub fn type_of(source: &str, name: &str) -> String {
    let (out, checker) = check(source);
    assert_eq!(render(&out), "", "in\n{source}");
    checker.pretty(&checker.type_of(name).unwrap_or_else(|| panic!("no {name}")))
}
