//! Each `tests/snapshots/<name>.mt` is a program, and `<name>.out` what its
//! derives write. `UPDATE=1 cargo test -p monty-derive` rewrites the second.

use monty_derive::expand;
use monty_syntax::ast::StmtKind;
use monty_syntax::{format_source, parse};
use std::fs;
use std::path::Path;

fn run(source: &str) -> monty_syntax::Result<Vec<(String, String)>> {
    expand(&parse(source)?)
}

#[test]
fn snapshots() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    let mut seen = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "mt") {
            continue;
        }
        seen += 1;
        let made = run(&fs::read_to_string(&path).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut shown = String::new();
        for (name, source) in made {
            parse(&source).unwrap_or_else(|e| panic!("{name}: {e}\n{source}"));
            assert_eq!(format_source(&source).unwrap(), source, "{name} is not laid out");
            shown += &format!("#### {name}\n\n{source}\n");
        }
        let want = path.with_extension("out");
        if std::env::var_os("UPDATE").is_some() {
            fs::write(&want, shown).unwrap();
        } else {
            assert_eq!(shown, fs::read_to_string(&want).unwrap_or_default(), "{}", path.display());
        }
    }
    assert!(seen >= 6);
}

#[track_caller]
fn refuses(source: &str, line: u32, says: &str) {
    let e = run(source).expect_err(source);
    assert_eq!(e.line, line, "{e}");
    assert!(e.to_string().contains(says), "{e}");
}

#[test]
fn what_cannot_be_derived_says_why() {
    refuses("@derive(Rwo)\ntype A = {x: num}\n", 1, "no derive named Rwo");
    refuses("@derive()\ntype A = {x: num}\n", 1, "@derive(Row, Csv)");
    refuses("@derive(Http)\ntype A = {x: num}\n", 1, "a type takes Row, Csv, Args, Gen");
    refuses("@derive(Row)\nservice S {\n  fn a() -> num\n}\n", 1, "a service takes Http, Cli");
    refuses("@derive(Row, Row)\ntype A = {x: num}\n", 1, "twice");
    refuses("@derive(Row(tabel: \"a\"))\ntype A = {x: num}\n", 1, "it has key and table");
    refuses("@derive(Row(key: \"b\"))\ntype A = {x: num}\n", 1, "no field b");
    refuses("@derive(Row)\ntype A = num\n", 1, "wants a record");
    refuses("@derive(Csv)\ntype A[T] = {x: T}\n", 1, "cannot tell what");
    refuses("let y = 1\n@derive(Csv)\ntype A = {x: num, pic: Image}\n", 2, "Image has no written form");
    refuses("@derive(Gen)\ntype A = {x: Image}\n", 1, "cannot make up Image for x");
    refuses("@derive(Gen)\ntype A = {x: A}\n", 1, "no end to making one");
}

#[test]
fn a_service_that_does_not_map_to_http_says_why() {
    let service = |op: &str| format!("type U = {{id: num}}\n@derive(Http)\nservice S {{\n{op}\n}}\n");
    refuses(&service("  fn get(id: num) -> U"), 4, "@get(\"/get\")");
    refuses(&service("  @get(\"/u/{key}\")\n  fn get(id: num) -> U"), 4, "names key");
    refuses(&service("  @get(\"/u\")\n  fn get(u: U) -> U"), 5, "@post(\"/u\")");
    refuses(&service("  @post(\"/u\")\n  fn add(a: U, b: U) -> U"), 5, "both want to be the body");
    refuses(&service("  @get(\"/u/{u}\")\n  fn get(u: U) -> U"), 5, "in the path");
    refuses(&service("  @get(\"/u/{a}\")\n  fn a(a: num) -> U\n  @get(\"/u/{b}\")\n  fn b(b: num) -> U"), 7, "same route");
    refuses(&service("  @get(\"/u\")\n  fn serve() -> U"), 5, "cannot be called serve");
    refuses(&service("  @post(\"/u\")\n  fn feed() -> Stream[U]"), 5, "only a @get");
    refuses(&service("  @get(\"/u\")\n  fn pic() -> Image"), 5, "Image has no JSON form");
}

/// `tests/programs` holds an app for each derive, to run with `monty test`.
#[test]
fn programs_expand() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs");
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let source = fs::read_to_string(&path).unwrap();
        let made = run(&source).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(!made.is_empty(), "{}", path.display());
        assert_eq!(format_source(&source).unwrap(), source, "{} is not laid out", path.display());
    }
}

#[test]
fn a_derive_joins_the_tree_after_its_declaration() {
    let src = "@derive(Csv)\ntype A = {x: num}\nlet y = 1\n@derive(Gen)\ntype B = {x: num}\n";
    let tree = monty_derive::parse(src).unwrap();
    let shape: Vec<String> = tree
        .iter()
        .map(|s| match &s.kind {
            StmtKind::Type { name, .. } => format!("type {name}"),
            StmtKind::Module { name, body } => {
                assert!(!body.is_empty());
                format!("module {name} at {}", s.pos.line)
            }
            _ => "other".into(),
        })
        .collect();
    assert_eq!(shape, ["type A", "module A at 1", "other", "type B", "module B at 4"]);
}
