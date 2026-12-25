//! What the checker says about programs already settled elsewhere: small cases,
//! the golden errors, and every program in the repository.

mod common;

use common::{check, check_with, errors, loader, programs, render, root};
use std::fs;
use std::path::{Path, PathBuf};

const CASES: &str = include_str!("reference.txt");
const NEXT: &str = "\n%%%%\n";
const SAYS: &str = "\n%%\n";

/// Each case is a program, then what is said about it and the types its names
/// end up with. `MONTY_GOLDEN=regen` records them again, so a deliberate change
/// arrives as a diff.
#[test]
fn every_case_reads_as_recorded() {
    let regen = std::env::var("MONTY_GOLDEN").is_ok_and(|v| v == "regen");
    let mut wrong = Vec::new();
    let mut recorded = Vec::new();
    for case in CASES.trim_end().split(NEXT) {
        let (source, want) = case.split_once(SAYS).unwrap_or((case, ""));
        let (out, checker) = check(source);
        let mut got = render(&out);
        if out.diags.is_empty() {
            let mut names: Vec<_> = checker.names().collect();
            names.sort_by_key(|(_, b)| (b.line, b.col));
            for (name, b) in names {
                let shown = checker.pretty(&b.ty);
                got += &format!("{name}: {shown}\n");
            }
        }
        if got.trim_end() != want.trim_end() {
            wrong.push(format!("{source}\n-- want\n{want}\n-- got\n{got}"));
        }
        recorded.push(format!("{source}{SAYS}{}", got.trim_end()));
    }
    if regen {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference.txt");
        fs::write(path, recorded.join(NEXT) + "\n").expect("the record is written");
        return;
    }
    assert!(wrong.is_empty(), "{} cases differ\n{}", wrong.len(), wrong.join("\n====\n"));
}

#[test]
fn a_golden_error_is_word_for_word() {
    let mut seen = 0;
    for name in [
        "arity", "dist", "exhaustive", "field", "method", "pipe_arity", "pipe_method", "pretty_types", "tuple", "type",
        "unknown_name",
    ] {
        let path = root().join(format!("tests/golden/error_{name}.mt"));
        let (Ok(source), Ok(want)) = (fs::read_to_string(&path), fs::read_to_string(path.with_extension("out"))) else {
            panic!("{} is gone", path.display());
        };
        let (out, _) = check_with(loader(), Some(path), &source);
        assert_eq!(render(&out), want, "error_{name}");
        seen += 1;
    }
    assert_eq!(seen, 11);
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !name.starts_with('.') && !name.starts_with("target") && name != "node_modules" && name != "monty-derive" {
                collect(&path, out);
            }
        } else if name.ends_with(".mt") {
            out.push(path);
        }
    }
}

/// The golden errors are wrong on purpose, and the derive crate's programs call
/// functions that only exist once a derive has written them. `builtins.mt` describes functions
/// with a type no program can write, and `prelude.mt` declares the services
/// every other program starts with.
#[test]
fn every_program_here_is_accepted() {
    let mut files = Vec::new();
    collect(&root(), &mut files);
    files.sort();
    let mut wrong = Vec::new();
    let mut seen = 0;
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let caught = ["error_convert.mt", "error_divide.mt", "error_fail.mt", "error_runtime.mt"];
        let skip = name.starts_with("error_") && !caught.contains(&&*name);
        if skip || name == "prelude.mt" || path.ends_with("monty/builtins.mt") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("a readable file");
        let Ok(tree) = monty_syntax::parse(&source) else {
            wrong.push(format!("{} does not parse", path.display()));
            continue;
        };
        let out = monty_check::Checker::new(Some(path.clone()), loader()).check(&tree);
        if !out.diags.is_empty() {
            wrong.push(format!("{}\n{}", path.display(), render(&out)));
        }
        seen += 1;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(seen > 50, "only {seen} programs were found");
    assert!(programs().join("tables.mt").exists());
}

#[test]
fn a_hole_knows_what_would_fit() {
    let (out, checker) = check("let x = 1\nlet y: num[] = [x, ?]\nlet z = \"a\" + ?");
    let wanted: Vec<_> = out.holes.iter().map(|h| checker.pretty(&h.required)).collect();
    assert_eq!(wanted, ["num", "str"]);
    assert!(out.holes[0].scope.iter().any(|(n, _)| &**n == "x"));
}

#[test]
fn a_mix_up_of_frames_or_units_is_caught() {
    let setup = "use \"robot\"\nlet a = robot.from_wxyz(\"base\", \"tool\", 1, 0, 0, 0)\n\
                 let x: num[m] = 1\nlet d: num[deg] = 90\n";
    for (line, message) in [
        ("robot.then(a, a)", "from: \"tool\""),
        ("robot.turn(a, {frame: \"base\", x: x, y: x, z: x})", "argument wants"),
        ("robot.from_axis_angle(\"a\", \"b\", {x: d, y: d, z: d})", "num[deg]"),
        (
            "let v: Column[num[deg]] = robot.standardise(Column([d]), robot.stats(Column([d])))",
            "got Column[num]",
        ),
    ] {
        let found = errors(&format!("{setup}{line}"));
        assert!(found.iter().any(|m| m.contains(message)), "{line}: {found:?}");
    }
}
