//! `monty test`: test blocks, their cases, and the examples in doc comments.

use crate::doc::{examples, Doctest};
use crate::engine::{Cases, Engine, Test, Value};
use crate::out::{complain, print, say};
use crate::project;
use monty_syntax::ast::{Stmt, StmtKind};
use serde_json::json;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::Duration;

const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const CYAN: &str = "\x1b[36m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

/// How long a test may take when nobody says.
const PATIENCE: Duration = Duration::from_secs(60);

/// How every test in a run is started.
#[derive(Clone, Copy)]
struct Draw {
    seed: Option<u64>,
    limit: Option<Duration>,
}

impl Draw {
    /// A stable seed for one test. It comes from the name rather than the
    /// file's text, so a test's samples survive an unrelated edit. A seed from
    /// the command line moves every test, and leaves them apart.
    fn of(&self, path: &str, name: &str) -> u64 {
        let given = self.seed.map(u64::to_le_bytes);
        // FNV-1a, which is fixed for good where the standard hasher is not.
        let bytes = path.bytes().chain([0]).chain(name.bytes()).chain(given.into_iter().flatten());
        bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
    }
}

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

/// Where tests come from.
enum Subject {
    File(PathBuf),
    /// A file whose text may not be saved.
    Text(PathBuf, String),
    /// A package in the binary, as its name and source.
    Package(&'static str, &'static str),
}

impl Subject {
    fn shown(&self) -> String {
        match self {
            Subject::File(path) | Subject::Text(path, _) => path.display().to_string(),
            Subject::Package(name, _) => name.to_string(),
        }
    }

    fn source(&self) -> Result<String, String> {
        match self {
            Subject::File(path) => project::read(path),
            Subject::Text(_, source) => Ok(source.clone()),
            Subject::Package(_, source) => Ok(source.to_string()),
        }
    }

    fn engine(&self) -> Engine {
        match self {
            Subject::File(path) | Subject::Text(path, _) => Engine::file(path),
            Subject::Package(name, _) => Engine::shipped(name),
        }
    }
}

/// An argument that names something on disk is a place to look, and the one
/// that does not is a filter.
pub fn run(args: &[String], packages: bool, seed: Option<u64>, timeout: Option<Duration>) -> i32 {
    let limit = Some(timeout.unwrap_or(PATIENCE)).filter(|t| !t.is_zero());
    let draw = Draw { seed, limit };
    let on_disk = |a: &&String| !packages && Path::new(a).exists();
    let paths: Vec<String> = args.iter().filter(on_disk).cloned().collect();
    let words: Vec<&String> = args.iter().filter(|a| !on_disk(a)).collect();
    let filter = match words[..] {
        [] => None,
        [word] if !word.contains("::") && (word.ends_with(".mt") || word.ends_with('/')) => {
            complain!("error: no such file or directory '{word}'");
            return 1;
        }
        [word] => Some(word.as_str()),
        [..] => {
            complain!("error: monty test takes one filter, got '{}' and '{}'", words[0], words[1]);
            return 2;
        }
    };
    let files: Vec<Subject> = if packages {
        monty_std::PACKAGES.iter().map(|p| Subject::Package(p.name, p.source)).collect()
    } else {
        match project::files(&paths) {
            Ok(files) => files.into_iter().map(Subject::File).collect(),
            Err(status) => return status,
        }
    };
    if !live() {
        return summarise(files.iter().map(|p| test_file(p, filter, draw, &mut |_| {})).collect());
    }
    let width = files.iter().map(|p| p.shown().chars().count()).max().unwrap_or(0);
    let mut reports = Vec::new();
    for path in &files {
        let shown = path.shown();
        let mut started = false;
        let start = |started: &mut bool| {
            if !std::mem::replace(started, true) {
                print(&format!("  {shown:<width$}  "));
            }
        };
        let report = test_file(path, filter, draw, &mut |passed| {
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

/// How the tests of one file went, for a program to read. An error is why the
/// file did not run.
pub fn outcome(path: &str, source: Option<&str>, filter: Option<&str>, limit: Option<Duration>) -> Result<serde_json::Value, String> {
    let path = PathBuf::from(path);
    let subject = match source {
        Some(source) => Subject::Text(path, source.to_string()),
        None => Subject::File(path),
    };
    let draw = Draw { seed: None, limit: limit.or(Some(PATIENCE)) };
    let (passed, failures) = test_file(&subject, filter, draw, &mut |_| {}).outcome?;
    let one = |f: Failure| json!({"name": f.name, "message": f.message, "printed": f.output});
    Ok(json!({"passed": passed, "failures": failures.into_iter().map(one).collect::<Vec<_>>()}))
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

fn test_file(path: &Subject, filter: Option<&str>, draw: Draw, settle: &mut dyn FnMut(bool)) -> Report {
    let mut tally = Tally { passed: 0, failures: Vec::new(), settle };
    let outcome = tests_of(path, filter, draw, &mut tally);
    let (passed, failures) = (tally.passed, tally.failures);
    Report { shown: path.shown(), outcome: outcome.map(|()| (passed, failures)) }
}

fn tests_of(path: &Subject, filter: Option<&str>, draw: Draw, tally: &mut Tally) -> Result<(), String> {
    let source = path.source()?;
    let tree = monty_syntax::parse(&source).map_err(|e| e.to_string())?;
    let doctests: Vec<Doctest> = tree.iter().flat_map(|s| examples(s.doc.as_ref())).collect();
    let names: Vec<&str> = tree.iter().filter_map(test_name).collect();
    // A file with no tests must not run at all, or testing a project would
    // run every program in it.
    if names.is_empty() && doctests.is_empty() {
        return Ok(());
    }
    let shown = path.shown();
    let wanted = |name: &str| filter.is_none_or(|f| format!("{shown}::{name}").contains(f));
    let titles = || names.iter().map(|n| n.to_string()).chain(doctests.iter().map(title));
    // A filter may name one case of a table, and a case has no name until
    // the table is evaluated, so its test's name inside the filter will do.
    if !titles().any(|t| wanted(&t) || filter.is_some_and(|f| f.contains(&t))) {
        return Ok(());
    }

    let mut engine = path.engine();
    engine.limit(draw.limit);
    let tests = engine.captured(|e| e.load_tests(&source)).0?;
    for test in &tests {
        let name = test.name.as_str();
        // One draw of a table may differ from the next, so it is seeded too.
        engine.seed(draw.of(&shown, name));
        let (cases, output) = engine.captured(|e| e.cases(test));
        match cases {
            Err(message) => tally.note(name, Err(message), output),
            Ok(Cases::One) if wanted(name) => {
                engine.seed(draw.of(&shown, name));
                let (result, output) = engine.captured(|e| e.test(test, None));
                tally.note(name, result, output);
            }
            Ok(Cases::One) => {}
            Ok(Cases::Each(cases)) => {
                for case in cases {
                    let title = format!("{name} {}", engine.show(&case));
                    if wanted(&title) {
                        engine.seed(draw.of(&shown, &title));
                        let (result, output) = engine.captured(|e| e.test(test, Some(&case)));
                        tally.note(&title, result, output);
                    }
                }
            }
            Ok(Cases::Drawn(samples)) => {
                if wanted(name) {
                    let at = draw.of(&shown, name);
                    let (title, result, output) = drawn(&mut engine, test, &samples, at);
                    tally.note(&title, result, output);
                }
            }
        }
    }
    for doctest in &doctests {
        let title = title(doctest);
        if wanted(&title) {
            engine.seed(draw.of(&shown, &title));
            let (value, output) = engine.captured(|e| e.run(&doctest.expression));
            let result = value.map_err(String::from).and_then(|got| {
                let got = got.unwrap_or_default();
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
    test: &Test,
    samples: &[Value],
    seed: u64,
) -> (String, Result<(), String>, String) {
    let attempt = |engine: &mut Engine, case: &Value| {
        engine.seed(seed);
        engine.captured(|e| e.test(test, Some(case)))
    };
    for case in samples {
        let (Err(message), output) = attempt(engine, case) else { continue };
        let (mut smallest, mut message, mut output) = (case.clone(), message, output);
        for smaller in engine.smaller(case, samples) {
            if let (Err(m), o) = attempt(engine, &smaller) {
                (smallest, message, output) = (smaller, m, o);
                break;
            }
        }
        return (format!("{} {}", test.name, engine.show(&smallest)), Err(message), output);
    }
    (test.name.clone(), Ok(()), String::new())
}

fn test_name(s: &Stmt) -> Option<&str> {
    match &s.kind {
        StmtKind::Test { name, .. } => Some(name),
        _ => None,
    }
}

fn title(d: &Doctest) -> String {
    format!("doc {}", d.expression)
}
