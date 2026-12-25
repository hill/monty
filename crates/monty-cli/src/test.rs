//! `monty test`: test blocks, their cases, and the examples in doc comments.

use crate::doc::{examples, Doctest};
use crate::engine::{Cases, Engine};
use crate::out::{complain, print, say};
use crate::project;
use monty_syntax::ast::{Stmt, StmtKind};
use std::io::IsTerminal;
use std::path::Path;

const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const CYAN: &str = "\x1b[36m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

struct Failure {
    name: String,
    message: String,
    /// What the test printed before it failed.
    output: String,
}

/// One file's outcomes. `settle` hears each test the moment it ends, so a
/// live row fills in as the file runs.
struct Tally<'a> {
    passed: usize,
    failures: Vec<Failure>,
    settle: &'a mut dyn FnMut(bool),
}

impl Tally<'_> {
    fn note(&mut self, name: &str, result: Result<(), String>, output: String) {
        (self.settle)(result.is_ok());
        match result {
            Ok(()) => self.passed += 1,
            Err(message) => self.failures.push(Failure { name: name.to_string(), message, output }),
        }
    }
}

struct Report {
    shown: String,
    /// Why the file did not run at all, or how each test went.
    outcome: Result<(usize, Vec<Failure>), String>,
}

pub fn run(filter: Option<&str>) -> i32 {
    let files = project::files();
    if !live() {
        return summarise(files.iter().map(|p| test_file(p, filter, &mut |_| {})).collect());
    }
    let width = files.iter().map(|p| p.display().to_string().chars().count()).max().unwrap_or(0);
    let mut reports = Vec::new();
    for path in &files {
        let shown = path.display().to_string();
        let mut started = false;
        let start = |started: &mut bool| {
            if !std::mem::replace(started, true) {
                print(&format!("  {shown:<width$}  "));
            }
        };
        let report = test_file(path, filter, &mut |passed| {
            start(&mut started);
            print(&if passed { format!("{GREEN}●{RESET}") } else { format!("{RED}✗{RESET}") });
        });
        match &report.outcome {
            Err(_) => {
                start(&mut started);
                say!("{RED}✗  did not run{RESET}");
            }
            Ok((0, failures)) if failures.is_empty() => {}
            Ok((passed, failures)) => {
                let failed = match failures.len() {
                    0 => String::new(),
                    n => format!("  {RED}{n} failed{RESET}"),
                };
                say!("  {DIM}{passed}{RESET}{failed}");
            }
        }
        reports.push(report);
    }
    summarise_live(&reports)
}

/// Coloured output that grows as tests settle. A pipe gets plain text, so
/// what is captured stays readable.
fn live() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    !set("NO_COLOR") && (set("MONTY_COLOR") || std::io::stdout().is_terminal())
}

fn totals(reports: &[Report]) -> (usize, usize) {
    reports.iter().fold((0, 0), |(passed, failed), r| match &r.outcome {
        Err(_) => (passed, failed + 1),
        Ok((p, f)) => (passed + p, failed + f.len()),
    })
}

fn total_line(passed: usize, failed: usize) -> String {
    if failed > 0 { format!("{passed} passed, {failed} failed") } else { format!("{passed} passed") }
}

fn summarise(reports: Vec<Report>) -> i32 {
    let mut rows = Vec::new();
    for r in &reports {
        match &r.outcome {
            Err(message) => complain!("{}: {message}", r.shown),
            Ok((passed, failures)) => {
                for f in failures {
                    complain!("{}: {}", r.shown, f.name);
                    f.message.lines().for_each(|l| complain!("    {l}"));
                    if !f.output.trim().is_empty() {
                        f.output.trim_end().lines().for_each(|l| complain!("    | {l}"));
                    }
                }
                if passed + failures.len() > 0 {
                    rows.push((&r.shown, *passed, failures.len()));
                }
            }
        }
    }
    let (passed, failed) = totals(&reports);
    if rows.is_empty() {
        if failed > 0 {
            return 1;
        }
        say!("no tests found");
        return 0;
    }
    let width = rows.iter().map(|(name, ..)| name.chars().count()).max().unwrap_or(0);
    for (name, passed, failed) in rows {
        let failed = if failed > 0 { format!("  {failed} FAILED") } else { String::new() };
        say!("  {name:<width$}  {passed:3}{failed}");
    }
    say!("\n{}", total_line(passed, failed));
    i32::from(failed > 0)
}

fn summarise_live(reports: &[Report]) -> i32 {
    let (passed, failed) = totals(reports);
    if passed + failed == 0 {
        say!("no tests found");
        return 0;
    }
    if failed > 0 {
        say!("");
    }
    for r in reports {
        if let Err(message) = &r.outcome {
            say!("{RED}✗ {} did not run{RESET}", r.shown);
            detail(message, "");
        }
    }
    for r in reports {
        for f in r.outcome.iter().flat_map(|(_, failures)| failures) {
            say!("{RED}✗ {} :: {}{RESET}", r.shown, f.name);
            detail(&f.message, &f.output);
        }
    }
    let tint = if failed > 0 { RED } else { GREEN };
    say!("\n{BOLD}{tint}{}{RESET}", total_line(passed, failed));
    i32::from(failed > 0)
}

fn detail(message: &str, output: &str) {
    for line in message.lines() {
        if line.trim_start().starts_with("try:") {
            say!("    {CYAN}{}{RESET}", line.trim());
        } else {
            say!("    {line}");
        }
    }
    if !output.trim().is_empty() {
        output.trim_end().lines().for_each(|l| say!("    {DIM}| {l}{RESET}"));
    }
}

fn test_file(path: &Path, filter: Option<&str>, settle: &mut dyn FnMut(bool)) -> Report {
    let mut tally = Tally { passed: 0, failures: Vec::new(), settle };
    let outcome = tests_of(path, filter, &mut tally);
    let (passed, failures) = (tally.passed, tally.failures);
    Report { shown: path.display().to_string(), outcome: outcome.map(|()| (passed, failures)) }
}

fn tests_of(path: &Path, filter: Option<&str>, tally: &mut Tally) -> Result<(), String> {
    let source = project::read(path)?;
    let tree = monty_syntax::parse(&source).map_err(|e| e.to_string())?;
    let doctests: Vec<Doctest> = tree.iter().flat_map(|s| examples(s.doc.as_ref())).collect();
    let names: Vec<&str> = tree.iter().filter_map(test_name).collect();
    // A file with no tests must not run at all, or testing a project would
    // run every program in it.
    if names.is_empty() && doctests.is_empty() {
        return Ok(());
    }
    let shown = path.display().to_string();
    let wanted = |name: &str| filter.is_none_or(|f| format!("{shown}::{name}").contains(f));
    let titles = || names.iter().map(|n| n.to_string()).chain(doctests.iter().map(title));
    // A filter may name one case of a table, and a case has no name until
    // the table is evaluated, so its test's name inside the filter will do.
    if !titles().any(|t| wanted(&t) || filter.is_some_and(|f| f.contains(&t))) {
        return Ok(());
    }

    let mut engine = Engine::file(path);
    engine.captured(|e| e.load_tests(&source)).0?;
    for name in names {
        // One draw of a table may differ from the next, so it is seeded too.
        engine.seed(seed(&shown, name));
        let (cases, output) = engine.captured(|e| e.cases(name));
        match cases {
            Err(message) => tally.note(name, Err(message), output),
            Ok(Cases::One) if wanted(name) => {
                engine.seed(seed(&shown, name));
                let (result, output) = engine.captured(|e| e.test(name, None));
                tally.note(name, result, output);
            }
            Ok(Cases::One) => {}
            Ok(Cases::Each(cases)) => {
                for case in cases {
                    let title = format!("{name} {}", engine.show(&case));
                    if wanted(&title) {
                        engine.seed(seed(&shown, &title));
                        let (result, output) = engine.captured(|e| e.test(name, Some(&case)));
                        tally.note(&title, result, output);
                    }
                }
            }
            Ok(Cases::Drawn(samples)) => {
                if wanted(name) {
                    let at = seed(&shown, name);
                    let (title, result, output) = drawn(&mut engine, name, samples, at);
                    tally.note(&title, result, output);
                }
            }
        }
    }
    for doctest in &doctests {
        let title = title(doctest);
        if wanted(&title) {
            engine.seed(seed(&shown, &title));
            let (value, output) = engine.captured(|e| e.example(&doctest.expression));
            let result = value.and_then(|got| {
                let got = got.trim();
                if got == doctest.expected {
                    return Ok(());
                }
                Err(format!("line {}: expected {}\n    got      {got}", doctest.line, doctest.expected))
            });
            tally.note(&title, result, output);
        }
    }
    Ok(())
}

/// A test over a distribution is one test. It fails on the smallest value
/// that fails, since a small counterexample is the one worth reading.
fn drawn(
    engine: &mut Engine,
    name: &str,
    samples: Vec<crate::engine::Case>,
    seed: u64,
) -> (String, Result<(), String>, String) {
    let attempt = |engine: &mut Engine, case: &crate::engine::Case| {
        engine.seed(seed);
        engine.captured(|e| e.test(name, Some(case)))
    };
    for case in samples {
        let (Err(message), output) = attempt(engine, &case) else { continue };
        let (mut smallest, mut message, mut output) = (case, message, output);
        let mut tries = 0;
        'shrink: while tries < SHRINKS {
            for smaller in engine.smaller(&smallest) {
                tries += 1;
                if let (Err(m), o) = attempt(engine, &smaller) {
                    (smallest, message, output) = (smaller, m, o);
                    continue 'shrink;
                }
                if tries >= SHRINKS {
                    break;
                }
            }
            break;
        }
        return (format!("{name} {}", engine.show(&smallest)), Err(message), output);
    }
    (name.to_string(), Ok(()), String::new())
}

/// The most smaller values to try before settling.
const SHRINKS: usize = 1000;

fn test_name(s: &Stmt) -> Option<&str> {
    match &s.kind {
        StmtKind::Test { name, .. } => Some(name),
        _ => None,
    }
}

fn title(d: &Doctest) -> String {
    format!("doc {}", d.expression)
}

/// A stable seed for one test. It comes from the name rather than the file's
/// text, so a test's samples survive an unrelated edit.
fn seed(path: &str, name: &str) -> u64 {
    // FNV-1a, which is fixed for good where the standard hasher is not.
    path.bytes().chain([0]).chain(name.bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
