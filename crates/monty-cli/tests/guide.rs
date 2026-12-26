//! Every program in docs/guide and the README runs, and prints what the page
//! says it does.
//!
//! The guide is what the website publishes, so each ```monty block runs under
//! a fixed seed and is held to the ```text block that follows it. A
//! ```monty-error block is one the page shows being refused, and has to be
//! refused with the message quoted.

use monty_vm::{Cases, Program, Stop, Value};
use std::path::{Path, PathBuf};

struct Block {
    page: String,
    line: usize,
    refused: bool,
    code: String,
    shown: Option<String>,
}

/// The fenced blocks of a page with the line each starts at, and what is
/// between them.
fn fences(text: &str) -> Vec<(usize, &str, String, bool)> {
    let (mut out, mut open, mut apart) = (Vec::new(), None::<(usize, &str, String)>, false);
    for (i, line) in text.lines().enumerate() {
        match (&mut open, line.strip_prefix("```")) {
            (Some(_), Some("")) => {
                let (at, kind, body) = open.take().expect("a block is open");
                out.push((at, kind, body, apart));
                apart = false;
            }
            (Some((.., body)), _) => {
                *body += line;
                body.push('\n');
            }
            (None, Some(kind)) => open = Some((i + 1, kind, String::new())),
            (None, None) => apart |= !line.trim().is_empty(),
        }
    }
    assert!(open.is_none(), "a block is never closed");
    out
}

fn blocks(root: &Path) -> Vec<Block> {
    let guide = std::fs::read_dir(root.join("docs/guide")).expect("docs/guide is there");
    let mut pages: Vec<PathBuf> = guide.flatten().map(|e| e.path()).collect();
    pages.retain(|p| p.extension().is_some_and(|e| e == "md") && !p.ends_with("README.md"));
    pages.push(root.join("README.md"));
    pages.sort();
    let mut out: Vec<Block> = Vec::new();
    for path in pages {
        let page = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).expect("the page reads");
        let mut before = false;
        for (line, kind, body, apart) in fences(&text) {
            let runs = matches!(kind, "monty" | "monty-error");
            if runs {
                out.push(Block { page: page.clone(), line, refused: kind != "monty", code: body, shown: None });
            } else if let (true, false, "text", Some(last)) = (before, apart, kind, out.last_mut()) {
                last.shown = Some(body);
            }
            before = runs;
        }
    }
    out
}

/// What a reader of the page would see.
fn run(code: &str) -> Result<String, Stop> {
    let mut program = Program::new(None, monty_std::PACKAGES);
    program.seed(7);
    let (value, printed) = program.captured(|p| p.enter(code).map(|v| v.map(|v| p.present(&v))));
    Ok(match value? {
        Some(value) => format!("{printed}{value}"),
        None => printed,
    })
}

fn run_tests(code: &str) -> Result<(), Stop> {
    let mut program = Program::new(None, monty_std::PACKAGES);
    program.seed(7);
    let (result, _) = program.captured(|p| {
        for test in p.load_tests(code)? {
            let cases = match p.cases(&test)? {
                Cases::One => vec![Value::Nil],
                Cases::Each(cases) | Cases::Drawn(cases) => cases,
            };
            for case in cases {
                p.test(&test, Some(&case))?;
            }
        }
        Ok(())
    });
    result
}

#[test]
fn every_example_does_what_its_page_says() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the repository is there");
    // The examples name files in examples/. Nothing else of the repository is
    // in reach, or a folder of a package's name would stand in for it.
    let place = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("guide");
    std::fs::create_dir_all(&place).expect("a place to run");
    if !place.join("examples").exists() {
        std::os::unix::fs::symlink(root.join("examples"), place.join("examples")).expect("a link to the examples");
    }
    std::env::set_current_dir(&place).expect("a place to run");
    // No page's example may start a model.
    std::env::set_var("MONTY_FAKE", "1");
    let only = std::env::var("MONTY_GUIDE").ok();
    let all = blocks(&root);
    assert!(all.len() > 50, "only {} examples were found", all.len());
    let mut wrong = Vec::new();
    for b in all.iter().filter(|b| only.as_ref().is_none_or(|p| *p == b.page)) {
        let at = format!("{}.md:{}", b.page, b.line);
        let shown = b.shown.as_deref().map(str::trim);
        match (run(&b.code), b.refused) {
            (Err(e), false) => wrong.push(format!("{at} does not run\n{e}")),
            (Ok(_), true) => wrong.push(format!("{at} runs, and the page says it is refused")),
            (Ok(got), false) if shown.is_some_and(|s| s != got.trim()) => {
                wrong.push(format!("{at} prints something else\n{got}"))
            }
            (Err(e), true) if shown.is_some_and(|s| s != e.to_string().trim()) => {
                wrong.push(format!("{at} is refused with something else\n{e}"))
            }
            _ => {}
        }
        if !b.refused {
            if let Err(e) = run_tests(&b.code) {
                wrong.push(format!("{at} has a test that fails\n{e}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n\n{} wrong", wrong.join("\n\n"), wrong.len());
}
