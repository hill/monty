use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A project of its own, which is also its home, so nothing installed for
/// the user can change a result.
struct Project(PathBuf);

impl Project {
    fn new(files: &[(&str, &str)]) -> Project {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("monty-cli-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = Project(dir);
        files.iter().for_each(|(name, text)| project.write(name, text));
        project
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_monty"));
        c.args(args).current_dir(&self.0).env("HOME", &self.0);
        for name in ["NO_COLOR", "MONTY_COLOR", "MONTY_PATH", "MONTY_DEBUG", "COLUMNS"] {
            c.env_remove(name);
        }
        c
    }

    fn run(&self, args: &[&str]) -> Ran {
        self.feed(args, "")
    }

    fn feed(&self, args: &[&str], input: &str) -> Ran {
        finish(&mut self.command(args), input)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn finish(command: &mut Command, input: &str) -> Ran {
    let mut child =
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // A command that takes no input may close its end first.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap().into()
}

#[derive(Debug)]
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

impl From<Output> for Ran {
    fn from(o: Output) -> Ran {
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        Ran { code: o.status.code(), out: text(o.stdout), err: text(o.stderr) }
    }
}

impl Ran {
    #[track_caller]
    fn is(&self, code: i32, out: &str) {
        assert_eq!((self.code, self.out.as_str()), (Some(code), out), "{}", self.err);
    }

    #[track_caller]
    fn fails_with(&self, code: i32, err: &str) {
        assert_eq!(self.code, Some(code), "{self:?}");
        assert!(self.err.contains(err), "{self:?}");
        assert!(!self.err.contains("panicked"), "{self:?}");
    }
}

fn run(args: &[&str]) -> Ran {
    Project::new(&[]).run(args)
}

// ── arguments ──────────────────────────────────────────────────────────

#[test]
fn a_command_with_the_wrong_arguments_prints_its_usage() {
    for args in [
        &["repl", "extra"][..],
        &["run"],
        &["fmt", "--chekc"],
        &["lint", "--jsno"],
        &["run", "--seed", "x", "a.mt"],
        &["run", "--seed"],
        &["run", "--sede", "1", "a.mt"],
        &["test", "--seed", "-1"],
        &["test", "--timeout"],
        &["test", "--timeout", "-1"],
        &["test", "--timeout=soon"],
        &["test", "--timeout", "nan"],
        &["new"],
        &["new", "one", "two"],
        &["guide", "one", "two"],
        &["lsp", "extra"],
        &["session", "extra"],
        &["-e"],
        &["-", "extra"],
        &["doc"],
        &["doc", "one", "two"],
        &["expand"],
        &["needs"],
    ] {
        run(args).fails_with(2, &format!("error: usage: monty {}", args[0]));
    }
    assert_eq!(run(&["fmt", "--chekc"]).err, "error: usage: monty fmt [--check] [paths]\n");
    assert_eq!(run(&["repl", "extra"]).err, "error: usage: monty repl\n");
}

#[test]
fn help_lists_the_commands() {
    let help = run(&["--help"]);
    assert_eq!(help.code, Some(0));
    for part in ["usage: monty <command>", "  repl ", "run [--seed N] <file.mt>", "fmt [--check]", "lint", "expand", "needs"] {
        assert!(help.out.contains(part), "{}", help.out);
    }
    assert!(!help.out.contains("monty repl"));
    assert_eq!(run(&["-h"]).out, help.out);
}

// ── running ────────────────────────────────────────────────────────────

#[test]
fn run_shows_the_trailing_value() {
    let p = Project::new(&[("value.mt", "{ok: true, time: 90s}\n")]);
    p.run(&["run", "value.mt"]).is(0, "{ok: true, time: 1m30s}\n");
    p.run(&["value.mt"]).is(0, "{ok: true, time: 1m30s}\n");
}

#[test]
fn run_passes_on_the_arguments_after_the_file() {
    let p = Project::new(&[("a.mt", "use \"sys\"\nprint(sys.args())\n")]);
    p.run(&["run", "a.mt", "one", "--two"]).is(0, "[\"one\", \"--two\"]\n");
    p.run(&["a.mt", "one"]).is(0, "[\"one\"]\n");
}

#[test]
fn a_shebang_is_a_comment() {
    let p = Project::new(&[("tool.mt", "#!/usr/bin/env monty\nprint(2 + 2)\n")]);
    p.run(&["tool.mt"]).is(0, "4\n");
}

#[test]
fn inline_code_prints_its_trailing_value() {
    run(&["-e", "1 + 2"]).is(0, "3\n");
    run(&["-e", "-1 + 2"]).is(0, "1\n");
    run(&["-e", "let x = 1"]).is(0, "");
    run(&["-e", "sys.md5(\"abc\")"]).is(0, "\"900150983cd24fb0d6963f7d28e17f72\"\n");
    run(&["-e", "nope"]).fails_with(1, "unknown name 'nope'");
}

#[test]
fn standard_input_is_a_program() {
    Project::new(&[]).feed(&["-"], "let x = 2\nx * 3").is(0, "6\n");
}

#[test]
fn a_file_writes_its_imports_down() {
    let p = Project::new(&[("a.mt", "sys.cwd()\n")]);
    p.run(&["a.mt"]).fails_with(1, "unknown name");
}

#[test]
fn a_program_reports_every_mistake_and_runs_nothing() {
    let p = Project::new(&[("a.mt", "print(\"ran\")\nnope\nnada\n")]);
    let ran = p.run(&["a.mt"]);
    ran.fails_with(1, "error (line 2, col 1): unknown name 'nope'");
    ran.fails_with(1, "error (line 3, col 1): unknown name 'nada'");
    assert_eq!(ran.out, "");
}

#[test]
fn a_failure_at_run_time_keeps_what_was_printed() {
    let p = Project::new(&[("a.mt", "print(\"before\")\nlet xs = [1]\nxs[4]\n")]);
    let ran = p.run(&["a.mt"]);
    ran.fails_with(1, "error (line 3): ");
    assert_eq!(ran.out, "before\n");
}

#[test]
fn a_path_that_will_not_open_reports_one_line() {
    let p = Project::new(&[("bin.mt", ""), ("dir/a.mt", "")]);
    p.run(&["run", "dir"]).fails_with(1, "error: 'dir' is a directory, not a monty file\n");
    assert_eq!(p.run(&["gone.mt"]).err, "error: no such file 'gone.mt'\n");
    assert_eq!(p.run(&["zzzz"]).err, "error: no such file 'zzzz'\n");
    assert_eq!(p.run(&["tets"]).err, "error: no such command or file 'tets'\n  try: monty test\n");
    std::fs::write(p.0.join("bin.mt"), [0xff, 0xfe, 0]).unwrap();
    p.run(&["bin.mt"]).fails_with(1, "not UTF-8");
}

#[test]
#[cfg(unix)]
fn a_file_that_may_not_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new(&[("locked.mt", "1")]);
    let path = p.0.join("locked.mt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o0)).unwrap();
    // The superuser can read it regardless.
    if std::fs::read(&path).is_err() {
        assert_eq!(p.run(&["locked.mt"]).err, "error: cannot read 'locked.mt': permission denied\n");
    }
}

#[test]
fn deep_nesting_is_not_a_crash() {
    let deep = format!("{}1{}", "(".repeat(20_000), ")".repeat(20_000));
    let p = Project::new(&[("deep.mt", &deep)]);
    let ran = p.run(&["deep.mt"]);
    assert!(ran.code.is_some_and(|c| c <= 1), "{ran:?}");
}

#[test]
fn an_interrupt_and_a_closed_pipe_exit_quietly() {
    let p = Project::new(&[]);
    let mut spin = p.command(&["-e", "let x = 0\nwhile true { x = x + 1 }"]);
    let child = spin.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    interrupt(child.id());
    let ran: Ran = child.wait_with_output().unwrap().into();
    assert_eq!((ran.code, ran.err.as_str()), (Some(130), ""));

    let mut count = p.command(&["-e", "for i in range(1000000) { print(i) }"]);
    let mut child = count.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut some = [0; 10];
    child.stdout.take().unwrap().read_exact(&mut some).unwrap();
    let ran: Ran = child.wait_with_output().unwrap().into();
    assert_eq!((ran.code, ran.err.as_str()), (Some(141), ""));
}

fn interrupt(pid: u32) {
    // Safety: the process is a child this test started and has not reaped.
    unsafe { libc::kill(pid as i32, libc::SIGINT) };
}

// ── fmt and lint ───────────────────────────────────────────────────────

#[test]
fn fmt_formats_every_file_in_the_project() {
    let p = Project::new(&[
        ("example.mt", "let   answer=choice([1,2,3])# result\n"),
        ("examples/nested.mt", "if true{print(\"yes\")}\n"),
        (".hidden/ignored.mt", "let x=1"),
        ("node_modules/ignored.mt", "let x=1"),
    ]);
    p.run(&["fmt"]).is(0, "example.mt\nexamples/nested.mt\n");
    assert_eq!(p.read("example.mt"), "let answer = choice([1, 2, 3])  # result\n");
    assert_eq!(p.read("examples/nested.mt"), "if true {\n  print(\"yes\")\n}\n");
    assert_eq!(p.read(".hidden/ignored.mt"), "let x=1");
    p.run(&["fmt"]).is(0, "");
    assert_eq!(std::fs::read_dir(&p.0).unwrap().count(), 4);
}

#[test]
fn fmt_check_lists_without_writing() {
    let p = Project::new(&[("messy.mt", "let x   =   1\n"), ("neat.mt", "let x = 1\n")]);
    p.run(&["fmt", "--check"]).is(1, "messy.mt\n");
    assert_eq!(p.read("messy.mt"), "let x   =   1\n");
}

#[test]
fn fmt_writes_nothing_when_a_file_will_not_parse() {
    let p = Project::new(&[("a.mt", "let x   =   1\n"), ("b.mt", "let = 1\n")]);
    p.run(&["fmt"]).fails_with(1, "b.mt: error (line 1): expected a name after let\n");
    assert_eq!(p.read("a.mt"), "let x   =   1\n");
}

#[test]
fn lint_checks_without_running() {
    let p = Project::new(&[("bad.mt", "print(unknown_name)\n")]);
    let ran = p.run(&["lint"]);
    ran.fails_with(1, "bad.mt:1:7: error: unknown name 'unknown_name'");
    assert_eq!(ran.out, "");
}

#[test]
fn lint_json_lists_findings() {
    let p = Project::new(&[("bad.mt", "let x = nope\n"), ("worse.mt", "\nlet = 1\n")]);
    let ran = p.run(&["lint", "--json"]);
    let found: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(ran.code, Some(1));
    assert_eq!((&found[0]["path"], &found[0]["line"], &found[0]["col"]), (&json!("bad.mt"), &json!(1), &json!(9)));
    assert!(found[0]["message"].as_str().unwrap().contains("unknown name"));
    let want = json!({"path": "worse.mt", "line": 2, "col": 0, "message": "expected a name after let", "hint": null});
    assert_eq!(found[1], want);
    Project::new(&[("good.mt", "let x = 1\n")]).run(&["lint", "--json"]).is(0, "[]\n");
}

#[test]
fn lint_reports_a_hole() {
    let p = Project::new(&[("a.mt", "fn f() -> num {\n  return ?\n}\n")]);
    p.run(&["lint"]).fails_with(1, "a.mt:2:10: error: typed hole remains in the program");
}

#[test]
fn a_hole_lists_what_fits() {
    let source = "type User = {id: num}\nlet count = 1\nlet name = \"a\"\nfn twice(n: num) -> num => n * 2\n\
                  fn f(near_by: num) -> num {\n  return ?\n}\nlet u: User = ?\nlet any = ?\n";
    let ran = Project::new(&[("a.mt", source)]).run(&["lint"]);
    assert_eq!(
        ran.err,
        "a.mt:6:10: error: typed hole remains in the program, where num fits\n  try: near_by, count, twice(...) or f(...)\n\
         a.mt:8:15: error: typed hole remains in the program, where User fits\n  try: write a User, since nothing in scope is one\n\
         a.mt:9:11: error: typed hole remains in the program\n"
    );
}

#[test]
fn lint_holds_a_notebook_to_one_owner_a_name() {
    let p = Project::new(&[("a.mt", "# %% one\nlet x = 1\n# %% one\nx = 2\nlet y = 1\n# %%\nlet y = 2\n")]);
    let ran = p.run(&["lint"]);
    ran.fails_with(1, "a.mt:3: error: duplicate cell name 'one'");
    ran.fails_with(1, "a.mt:4: error: cell 1 mutates 'x' from cell 0; define a new value with let instead");
    ran.fails_with(1, "a.mt:7: error: name 'y' is defined by both cell 1 and cell 2");
}

// ── doc, expand and needs ──────────────────────────────────────────────

const LIBRARY: &str = r#"## Adds one.
##
##   inc(1)  #=> 2
fn inc(n: num) -> num { return n + 1 }
fn _private() -> num { return 0 }
## A currency.
type C = "USD" or "AUD"
service Users {
  fn get(id: num) -> str
}
layer Fixed(name: str): Users {
  fn get(id: num) -> str => name
}
"#;

#[test]
fn doc_prints_a_files_public_names() {
    let p = Project::new(&[("lib.mt", LIBRARY)]);
    p.run(&["doc", "lib.mt"]).is(
        0,
        r#"fn inc(n: num) -> num
  Adds one.

    inc(1)  #=> 2

type C = "USD" or "AUD"
  A currency.

service Users {
  fn get(id: num) -> str
}

layer Fixed(name: str): Users
"#,
    );
}

#[test]
fn doc_json_holds_the_same_signatures() {
    let p = Project::new(&[("lib.mt", LIBRARY)]);
    let page: Value = serde_json::from_str(&p.run(&["doc", "--json", "lib.mt"]).out).unwrap();
    assert_eq!((&page["name"], &page["files"]), (&json!("lib"), &json!(["lib.mt"])));
    let want = json!({
        "name": "inc",
        "kind": "fn",
        "signature": "fn inc(n: num) -> num",
        "doc": "Adds one.\n\n  inc(1)  #=> 2",
        "doctests": [{"expression": "inc(1)", "expected": "2", "line": 3}],
        "file": "lib.mt",
        "line": 4,
    });
    assert_eq!(page["entries"][0], want);
}

#[test]
fn doc_finds_a_package() {
    let p = Project::new(&[("monty_packages/tiny/a.mt", "# A small package.\n#\n# More.\n\nlet size = 3\n")]);
    p.run(&["doc", "tiny"]).is(0, "let size: num\n");
    let page: Value = serde_json::from_str(&p.run(&["doc", "tiny", "--json"]).out).unwrap();
    assert_eq!((&page["summary"], &page["description"]), (&json!("A small package."), &json!("More.")));
    p.run(&["doc", "nowhere"]).fails_with(1, "nowhere: error: no package named 'nowhere'");
}

#[test]
fn needs_lists_what_each_function_reaches() {
    let p = Project::new(&[(
        "a.mt",
        "service Users {\n  fn get(id: num) -> str\n}\nfn greet(id: num) -> str => Users.get(id)\n\
         fn twice(id: num) -> str => greet(id) + greet(id)\nfn pure(n: num) -> num => n + 1\n",
    )]);
    p.run(&["needs", "a.mt"]).is(0, "greet  needs { Users }\ntwice  needs { Users }\npure   needs {}\n");
}

#[test]
fn expand_prints_what_a_derive_writes() {
    let p = Project::new(&[("a.mt", "@derive(Csv)\ntype P = {x: num}\n"), ("b.mt", "let x = 1\n")]);
    let ran = p.run(&["expand", "a.mt"]);
    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert!(ran.out.contains("read_csv"), "{ran:?}");
    p.run(&["expand", "b.mt"]).is(0, "");
}

// ── session ────────────────────────────────────────────────────────────

fn session(requests: &[&str]) -> Vec<Value> {
    let ran = Project::new(&[]).feed(&["session"], &(requests.join("\n") + "\n"));
    assert_eq!(ran.code, Some(0), "{ran:?}");
    ran.out.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn a_session_keeps_its_bindings_and_its_errors_apart() {
    let replies = session(&[
        r#"{"code": "let x = 2"}"#,
        r#"{"code": "x * 3"}"#,
        r#"{"session": "other", "code": "x"}"#,
        "",
        r#"{"code": "print(\"probe\")\n2 + 2"}"#,
        r#"{"reset": true}"#,
        r#"{"code": "x"}"#,
        r#"{"code": "sys.sha1(\"monty\")"}"#,
    ]);
    assert_eq!(replies[0], json!({"ok": true, "value": null, "printed": ""}));
    assert_eq!(replies[1]["value"], "6");
    assert_eq!(replies[2]["ok"], false);
    assert!(replies[2]["error"].as_str().unwrap().contains("unknown name 'x'"));
    assert_eq!(replies[3], json!({"ok": true, "value": "4", "printed": "probe\n"}));
    assert_eq!(replies[4]["ok"], true);
    assert_eq!(replies[5]["ok"], false);
    assert!(replies[6]["value"].as_str().unwrap().starts_with('"'));
}

#[test]
fn a_session_answers_nonsense_politely() {
    let replies = session(&["\"just a string\"", "{nope", r#"{"code": "1 + 1"}"#]);
    assert_eq!(replies[0]["error"], "a request is a JSON object");
    assert!(replies[1]["error"].as_str().unwrap().starts_with("malformed request: "));
    assert_eq!(replies[2]["value"], "2");
}

// ── repl ───────────────────────────────────────────────────────────────

#[test]
fn a_piped_repl_stays_plain() {
    let ran = Project::new(&[]).feed(&[], "{ok: true, name: \"car\", time: 90s}\nlet a = [1,\n2]\nlen(a)\nnope\n");
    assert_eq!(ran.code, Some(0));
    for part in ["{ok: true, name: \"car\", time: 1m30s}", "  ... ", "2\n", "error", "unknown name 'nope'"] {
        assert!(ran.out.contains(part), "{}", ran.out);
    }
    assert!(!ran.out.contains('\x1b'));
}

#[test]
fn interrupts_clear_an_entry_and_then_leave() {
    let p = Project::new(&[]);
    let mut child = p.command(&["repl"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let pause = || std::thread::sleep(Duration::from_millis(400));
    pause();
    stdin.write_all(b"let a = [1,\n").unwrap();
    pause();
    interrupt(child.id());
    pause();
    stdin.write_all(b"2 + 2\nwhile true { }\n").unwrap();
    pause();
    interrupt(child.id());
    pause();
    interrupt(child.id());
    pause();
    interrupt(child.id());
    let ran: Ran = child.wait_with_output().unwrap().into();
    assert_eq!(ran.code, Some(0));
    assert!(ran.out.contains("monty> 4\n"), "{}", ran.out);
    assert!(ran.out.contains("interrupted\n"), "{}", ran.out);
    assert_eq!(ran.out.matches("press ctrl-c again").count(), 1, "{}", ran.out);
}

/// Types into a REPL on a terminal of its own, and gives back the screen.
#[cfg(unix)]
fn typed(project: &Project, chunks: &[&str]) -> String {
    use std::os::fd::{FromRawFd, OwnedFd};
    let (mut parent, mut child) = (0, 0);
    // Safety: openpty fills in two descriptors, and each gets one owner.
    let (parent, child) = unsafe {
        let none = std::ptr::null_mut();
        assert_eq!(libc::openpty(&mut parent, &mut child, none, none.cast(), none.cast()), 0);
        (std::fs::File::from_raw_fd(parent), OwnedFd::from_raw_fd(child))
    };
    let mut process = project
        .command(&[])
        .env("TERM", "xterm-256color")
        .env("COLUMNS", "80")
        .stdin(child.try_clone().unwrap())
        .stdout(child.try_clone().unwrap())
        .stderr(child)
        .spawn()
        .unwrap();
    let mut screen = parent.try_clone().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let reader = std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        // The read fails rather than ends once the other side has closed.
        while let Ok(n @ 1..) = screen.read(&mut buffer) {
            sink.lock().unwrap().extend_from_slice(&buffer[..n]);
        }
    });
    let prompts = || seen.lock().unwrap().windows(3).filter(|w| *w == "y ─".as_bytes()[..3].as_ref()).count();
    let started = Instant::now();
    while prompts() == 0 && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    for chunk in chunks {
        std::thread::sleep(Duration::from_millis(300));
        (&parent).write_all(chunk.as_bytes()).unwrap();
    }
    assert_eq!(process.wait().unwrap().code(), Some(0));
    reader.join().unwrap();
    let seen = seen.lock().unwrap();
    String::from_utf8_lossy(&seen).into_owned()
}

#[test]
#[cfg(unix)]
fn a_block_types_without_a_continuation_prompt() {
    let p = Project::new(&[]);
    let screen = typed(
        &p,
        &["type Repo = {\r", "name: str\r", "}\r", "let r: Repo = json_of({name: \"cpython\"})\r", "r.na\t\r", "\x04"],
    );
    let mut plain = String::new();
    let mut rest = screen.as_str();
    while let Some((before, after)) = rest.split_once("\x1b[") {
        plain += before;
        rest = &after[after.find(|c: char| ('@'..='~').contains(&c)).unwrap() + 1..];
    }
    plain += rest;
    for part in ["▁▂▃▅▇█", "monty ─", "type Repo = {\r\n   name: str", " r.name", "\"cpython\""] {
        assert!(plain.contains(part), "no {part:?} in {plain}");
    }
    assert!(!plain.contains("..."));
    assert!(screen.contains("\x1b[35mtype\x1b[0m"));
    assert!(p.read(".monty/history").starts_with("type Repo = {\\n  name: str\\n}\n"));
}

// ── test ───────────────────────────────────────────────────────────────

fn tests(source: &str) -> Ran {
    Project::new(&[("a.mt", source)]).run(&["test"])
}

#[test]
fn test_counts_what_passed() {
    tests("test \"passes\" {\n  assert 1 + 1 == 2\n}\n").is(0, "  a.mt    1\n\n1 passed\n");
    tests("print(\"must not run\")\nlet x = 1\n").is(0, "no tests found\n");
}

#[test]
fn a_failing_test_reports_both_sides() {
    let ran = tests("test \"fails\" {\n  assert 1 + 1 == 3\n}\n");
    ran.fails_with(1, "a.mt: fails\n");
    for part in ["assert 1 + 1 == 3", "left:  2", "right: 3"] {
        ran.fails_with(1, part);
    }
    assert_eq!(ran.out, "  a.mt    0  1 FAILED\n\n0 passed, 1 failed\n");
}

#[test]
fn each_case_is_its_own_test() {
    let ran = tests("test \"adds\" for {a, want} in [\n  {a: 1, want: 1},\n  {a: 2, want: 99},\n] {\n  assert a == want\n}\n");
    ran.fails_with(1, "adds {a: 2, want: 99}");
    assert!(ran.out.contains("1 passed, 1 failed"));
    let ran = tests("test \"sizes\" for n in [1, 2] {\n  assert n > 0\n}\n");
    assert!(ran.out.contains("2 passed"), "{ran:?}");
}

#[test]
fn a_case_table_that_fails_keeps_the_other_passes() {
    let ran = tests("test \"fine\" { assert true }\ntest \"cases\" for n in [1 / 0] { assert n > 0 }\n");
    ran.fails_with(1, "division by zero");
    assert!(ran.out.contains("1 passed, 1 failed"));
}

#[test]
fn a_test_can_expect_a_failure() {
    let ran = tests(
        "test \"catches\" {\n  assert fails {\n    json_text(\"{nope\")\n  }\n}\n\
         test \"wrong\" {\n  assert fails {\n    let x = 1\n  }\n}\n",
    );
    ran.fails_with(1, "expected to fail, and did not");
    assert!(ran.out.contains("1 passed, 1 failed"));
}

#[test]
fn hooks_run_around_each_test() {
    let ran = tests(
        "before {\n  let base = [1, 2]\n}\nafter {\n  print(\"cleaned\")\n}\n\
         test \"one\" {\n  assert len(base) == 2\n}\ntest \"two\" {\n  print(\"seen\")\n  assert base[0] == 2\n}\n",
    );
    ran.fails_with(1, "    | seen\n    | cleaned\n");
    assert!(ran.out.contains("1 passed, 1 failed"));
}

#[test]
fn a_filter_leaves_other_files_unrun() {
    let p = Project::new(&[
        ("alpha.mt", "test \"a\" { assert true }\n"),
        ("beta.mt", "use \"sys\"\nlet done = sys.write(\"effect.txt\", \"ran\")\ntest \"b\" { assert true }\n"),
    ]);
    p.run(&["test", "alpha"]).is(0, "  alpha.mt    1\n\n1 passed\n");
    assert!(!p.0.join("effect.txt").exists());
    let p = Project::new(&[("a.mt", "test \"alpha\" {\n  assert true\n}\ntest \"beta\" {\n  assert false\n}\n")]);
    assert_eq!(p.run(&["test", "alpha"]).code, Some(0));
}

#[test]
fn doc_examples_are_tests() {
    let source = "## Adds one.\n##\n##   inc(1)  #=> 2\n##   inc(41)  #=> 41\nfn inc(n: num) -> num {\n  return n + 1\n}\n";
    let ran = tests(source);
    ran.fails_with(1, "doc inc(41)\n    line 4: expected 41\n        got      42\n");
    assert!(ran.out.contains("1 passed, 1 failed"));
    tests("## A note.\n##\n##   nope  #=> 1\nlet x = 1\n").fails_with(1, "unknown name 'nope'");
    tests("## A note.\nfn hi() -> str { return \"hi\" }\nprint(hi())\n").is(0, "no tests found\n");
    let p = Project::new(&[("a.mt", &format!("{source}test \"keep\" {{\n  assert true\n}}\n"))]);
    assert!(p.run(&["test", "keep"]).out.contains("1 passed"));
}

#[test]
fn endless_recursion_fails_one_test() {
    let ran = tests("fn deep(n: num) -> num {\n  return deep(n + 1)\n}\ntest \"deep\" {\n  assert deep(1) > 0\n}\ntest \"on\" { assert true }\n");
    ran.fails_with(1, "recursion");
    assert!(ran.out.contains("1 passed, 1 failed"));
}

#[test]
fn a_test_keeps_its_samples_through_an_unrelated_edit() {
    let source = "test \"draws\" {\n  print(sample(gauss(0, 1)))\n  assert false\n}\n";
    let drawn = |text: &str| tests(text).err.lines().last().unwrap().to_string();
    let first = drawn(source);
    assert!(first.starts_with("    | "), "{first}");
    assert_eq!(first, drawn(&format!("# a comment\n{source}")));
}

#[test]
fn a_seed_repeats_a_run_and_moves_every_test() {
    let p = Project::new(&[("a.mt", "use \"sys\"\nprint(sample(gauss(0, 1)), sys.args())\n")]);
    let run = |seed: &str| p.run(&["run", "--seed", seed, "a.mt", "--seed", "x"]).out;
    assert_eq!(run("7"), run("7"));
    assert_ne!(run("7"), run("8"));
    assert!(run("7").ends_with("[\"--seed\", \"x\"]\n"));
    let draw = "print(sample(gauss(0, 1)))\n  assert false\n}\n";
    let p = Project::new(&[("a.mt", &format!("test \"a\" {{\n  {draw}test \"b\" {{\n  {draw}"))]);
    let drawn = |args: &[&str]| {
        let ran = p.run(args);
        ran.err.lines().filter(|l| l.starts_with("    | ")).map(str::to_string).collect::<Vec<_>>()
    };
    let (plain, seven) = (drawn(&["test"]), drawn(&["test", "--seed", "7"]));
    assert_eq!((plain.len(), &seven), (2, &drawn(&["test", "--seed=7"])));
    assert!(plain[0] != seven[0] && plain[1] != seven[1] && seven[0] != seven[1], "{plain:?} {seven:?}");
}

#[test]
fn a_test_that_never_ends_fails_and_the_next_one_runs() {
    let p = Project::new(&[("a.mt", "test \"stuck\" {\n  while true {\n  }\n}\ntest \"fine\" {\n  assert true\n}\n")]);
    let ran = p.run(&["test", "--timeout", "0.3"]);
    ran.fails_with(1, "took longer than");
    assert!(ran.out.contains("1 passed, 1 failed"), "{ran:?}");
    p.run(&["test", "--timeout", "0", "fine"]).is(0, "  a.mt    1\n\n1 passed\n");
}

#[test]
fn a_test_over_a_distribution_reports_a_small_failure() {
    tests("test \"holds\" for n in uniform(0, 1) {\n  assert n < 2\n}\n").is(0, "  a.mt    1\n\n1 passed\n");
    let ran = tests("test \"breaks\" for n in uniform(0, 1000) {\n  assert n < 10\n}\n");
    let shown = ran.err.lines().next().unwrap().strip_prefix("a.mt: breaks ").unwrap();
    // A hundred samples reach well below 100, and the first is rarely there.
    assert!((10.0..100.0).contains(&shown.parse::<f64>().unwrap()), "{ran:?}");
    assert!(ran.out.contains("0 passed, 1 failed"));
}

#[test]
fn live_output_is_coloured_and_in_order() {
    let p = Project::new(&[
        ("a.mt", "test \"good\" {\n  assert true\n}\ntest \"bad\" {\n  assert 1 == 2\n}\n"),
        ("broken.mt", "let = nope"),
    ]);
    let ran = finish(p.command(&["test"]).env("MONTY_COLOR", "1"), "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""));
    let order = [
        "  a.mt       \x1b[32m●\x1b[0m\x1b[31m✗\x1b[0m  \x1b[2m1\x1b[0m  \x1b[31m1 failed\x1b[0m\n",
        "  broken.mt  \x1b[31m✗  did not run\x1b[0m\n",
        "\x1b[31m✗ broken.mt did not run\x1b[0m\n",
        "\x1b[31m✗ a.mt :: bad\x1b[0m\n",
        "left:  1",
        "\n\x1b[1m\x1b[31m1 passed, 2 failed\x1b[0m\n",
    ];
    let mut rest = ran.out.as_str();
    for part in order {
        let at = rest.find(part).unwrap_or_else(|| panic!("no {part:?} in {rest}"));
        rest = &rest[at + part.len()..];
    }
    let plain = finish(p.command(&["test"]).env("MONTY_COLOR", "1").env("NO_COLOR", "1"), "");
    assert!(!plain.out.contains('\x1b'));
}

// ── the recorded corpus ────────────────────────────────────────────────

#[test]
fn golden_programs_print_what_was_recorded() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut wrong = Vec::new();
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let (path, expected) = (entry.path(), entry.path().with_extension("out"));
        if path.extension().is_none_or(|e| e != "mt") || !expected.exists() {
            continue;
        }
        // It needs audio, video and models.
        if path.file_stem().is_some_and(|n| n == "media") {
            continue;
        }
        checked += 1;
        let home = Project::new(&[]);
        let mut command = home.command(&["run", "--seed", "7", path.to_str().unwrap()]);
        let ran = finish(command.current_dir(dir.join("../..")).env("MONTY_FAKE", "1"), "");
        let mut want = std::fs::read_to_string(expected).unwrap();
        // JSON keeps a whole number whole, because a server that wants an
        // integer refuses 1.0.
        if path.file_stem().is_some_and(|n| n == "schemas") {
            want = want.replace("1.0", "1").replace("2.0", "2");
        }
        if ran.out + &ran.err != want {
            wrong.push(path.file_stem().unwrap().to_string_lossy().into_owned());
        }
    }
    assert!(checked >= 20);
    assert!(wrong.is_empty(), "{} of {checked} differ: {wrong:?}", wrong.len());
}

#[test]
fn main_runs_after_the_file_and_never_in_a_test() {
    let source = "print(\"file\")\nfn main() { print(\"main\") }\ntest \"t\" { assert true }\n";
    let project = Project::new(&[("a.mt", source)]);
    let ran = project.run(&["run", "a.mt"]);
    assert_eq!(ran.out, "file\nmain\n");
    let tested = tests(source);
    assert!(!tested.out.contains("main"), "{}", tested.out);
}

#[test]
fn lint_checks_what_main_reaches() {
    let source = "service S { fn a() -> num }\nfn main() {\n  print(S.a())\n}\n";
    let project = Project::new(&[("a.mt", source)]);
    let ran = project.run(&["lint"]);
    assert_eq!(ran.code, Some(1));
    assert!(ran.err.contains("a.mt:2"), "{}", ran.err);
}

// ── paths ──────────────────────────────────────────────────────────────

const SPREAD: &[(&str, &str)] = &[
    ("one/a.mt", "let  a = 1\ntest \"a one\" { assert true }\n"),
    ("one/deep/b.mt", "let  b = nope\n"),
    ("one/build/c.mt", "let  c = nope\n"),
    ("two/d.mt", "let  d = 1\ntest \"d one\" { assert true }\ntest \"d two\" { assert true }\n"),
];

#[test]
fn lint_and_fmt_take_paths() {
    let p = Project::new(SPREAD);
    let ran = p.run(&["lint", "one"]);
    assert_eq!(ran.err.lines().next(), Some("one/deep/b.mt:1:10: error: unknown name 'nope'"));
    p.run(&["lint", "one/a.mt", "./two"]).is(0, "");
    p.run(&["fmt", "--check", "one", "one/a.mt"]).is(1, "one/a.mt\none/deep/b.mt\n");
    p.run(&["fmt", "two/d.mt"]).is(0, "two/d.mt\n");
    assert!(p.read("one/a.mt").starts_with("let  a"));
    for command in ["lint", "fmt", "test"] {
        p.run(&[command, "gone.mt"]).fails_with(1, "error: no such file or directory 'gone.mt'");
    }
}

#[test]
fn test_takes_paths_and_a_filter() {
    let p = Project::new(SPREAD);
    p.run(&["test", "two"]).is(0, "  two/d.mt    2\n\n2 passed\n");
    p.run(&["test", "two", "one"]).is(0, "  one/a.mt    1\n  two/d.mt    2\n\n3 passed\n");
    p.run(&["test", "two", "one/a.mt", "d two"]).is(0, "  two/d.mt    1\n\n1 passed\n");
    p.run(&["test", "two", "x y", "y z"]).fails_with(2, "takes one filter");
}

// ── new ────────────────────────────────────────────────────────────────

#[test]
fn every_kind_of_new_project_runs_and_passes() {
    for (flag, files) in [("--app", "main.mt"), ("--cli", "main.mt"), ("--lib", "lib.mt main.mt")] {
        let p = Project::new(&[]);
        let files: Vec<&str> = files.split(' ').collect();
        let listed: String = files.iter().map(|f| format!("my-thing/{f}\n")).collect();
        p.run(&["new", flag, "my-thing"]).is(0, &listed);
        p.run(&["lint"]).is(0, "");
        p.run(&["fmt", "--check"]).is(0, "");
        let tests = p.run(&["test"]);
        assert!(tests.code == Some(0) && tests.out.ends_with(" passed\n"), "{flag} {tests:?}");
    }
}

#[test]
fn a_new_command_line_and_library_run() {
    let p = Project::new(&[("poem.txt", "a rose is a rose is a rose")]);
    p.run(&["new", "count", "--cli"]);
    p.run(&["run", "count/main.mt", "poem.txt", "--top", "1"]).is(0, "3 a\n");
    p.run(&["new", "warm", "--lib"]);
    p.run(&["warm/main.mt"]).is(0, "69.8\n");
}

#[test]
fn a_new_app_answers_a_request() {
    let p = Project::new(&[]);
    p.run(&["new", "notes"]);
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut app = p.command(&["run", "notes/main.mt"]);
    let mut app = app.env("PORT", free.to_string()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let started = Instant::now();
    let answer = loop {
        if let Ok(mut c) = std::net::TcpStream::connect(("127.0.0.1", free)) {
            c.write_all(b"GET /notes HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
            let mut text = String::new();
            let _ = c.read_to_string(&mut text);
            break text;
        }
        if started.elapsed() > Duration::from_secs(20) {
            break String::new();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("[]"), "{answer:?}");
}

#[test]
fn new_refuses_what_it_cannot_make() {
    let p = Project::new(&[("full/a.mt", ""), ("file", "")]);
    std::fs::create_dir(p.0.join("empty")).unwrap();
    p.run(&["new", "full"]).fails_with(1, "error: 'full' is there already");
    p.run(&["new", "file"]).fails_with(1, "cannot write to 'file'");
    p.run(&["new", "empty"]).is(0, "empty/main.mt\n");
    p.run(&["new", "a", "--app", "--lib"]).fails_with(2, "a project is --app or --lib, not both");
    for name in ["", "..", "1st", "a b"] {
        p.run(&["new", name]).fails_with(2, "cannot name a project");
    }
}

// ── guide ──────────────────────────────────────────────────────────────

fn examples(card: &str) -> String {
    let blocks: Vec<&str> = card.split("```monty\n").skip(1).map(|b| b.split("```").next().unwrap()).collect();
    blocks.join("\n")
}

#[test]
fn every_example_in_the_guide_works() {
    let topics = run(&["guide"]).out;
    let want = "types tables units uncertainty services derives testing stats solve fit infer cause bio imaging http sqlite";
    assert_eq!(topics.split_whitespace().collect::<Vec<_>>().join(" "), want);
    for topic in topics.lines() {
        let card = run(&["guide", topic]);
        let code = examples(&card.out);
        assert_eq!(card.out.matches("```").count(), 2 * card.out.matches("```monty\n").count(), "{topic}");
        // Not by the topic's name, which would hide the package it is about.
        let p = Project::new(&[("card.mt", &code)]);
        let tests = p.run(&["test"]);
        assert!(tests.code == Some(0) && tests.out.ends_with(" passed\n"), "{topic} {tests:?}");
        assert_eq!(p.run(&["lint"]).err, "", "{topic}");
        p.run(&["card.mt"]).is(0, "");
        p.run(&["fmt", "--check"]).is(0, "");
    }
}

#[test]
fn what_the_guide_says_is_refused_is_refused() {
    let units = examples(&run(&["guide", "units"]).out);
    for wrong in ["let m: num[m] = 1\nlet s: num[s] = 1\nspeed(s, m)\n", "let m: num[m] = 1\nlet s: num[s] = 1\nm + s\n"] {
        let p = Project::new(&[("a.mt", &format!("{units}\n{wrong}"))]);
        assert_eq!(p.run(&["lint"]).code, Some(1), "{wrong}");
    }
    let doubt = examples(&run(&["guide", "uncertainty"]).out);
    let p = Project::new(&[("a.mt", &format!("{doubt}\nif takings > 1 {{\n  print(1)\n}}\n"))]);
    assert_eq!(p.run(&["lint"]).code, Some(1));
}

#[test]
fn a_topic_with_no_card_lists_the_ones_there_are() {
    run(&["guide", "monads"]).fails_with(2, "there is no card about 'monads'\n  try: types, tables,");
}

#[test]
fn disconnected_evidence_warns_without_failing_lint() {
    let source = "let x = gauss(100, 15)
let y = gauss(100, 15)
let alias = x
let evidence = y > 110
given(x, evidence)
given(gauss(100, 15), gauss(100, 15) > 110)
let d = gauss(10, 2) | observe(gauss(10, 2), 12, sd: 1)
given(alias, x > 110)
given(x, x + y > 110)
let connected = x | observe(x, 12, sd: 1)
let bits = 1 | 2
fn uncertain(a: Dist[num]) -> Dist[num] => given(a, evidence)
let other = gauss(1, 2)
other = x
given(x, other > 110)
";
    let p = Project::new(&[("evidence.mt", source)]);
    let ran = p.run(&["lint"]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(ran.err.matches("warning: the evidence shares no draws").count(), 3, "{}", ran.err);
    let ran = p.run(&["lint", "--json"]);
    let found: Vec<Value> = serde_json::from_str(&ran.out).unwrap();
    assert!(found.iter().all(|f| f["severity"] == "warning"));
    assert_eq!(found.iter().map(|f| f["line"].as_u64().unwrap()).collect::<Vec<_>>(), [5, 6, 7]);
}
