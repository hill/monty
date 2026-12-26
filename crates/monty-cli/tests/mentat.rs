//! Asks `monty mentat` about small projects. `mentat/reference.json` holds
//! what the first implementation of the protocol, `monty/mentat.py`,
//! answered to the same requests.

use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

struct Project(PathBuf);

impl Project {
    fn new(files: &[(&str, &str)]) -> Project {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("monty-mentat-{}-{n}", std::process::id())).join("root");
        std::fs::create_dir_all(&root).unwrap();
        let p = Project(root);
        files.iter().for_each(|(name, text)| p.write(name, text));
        p
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_monty"));
        c.args(args).current_dir(&self.0).env("HOME", &self.0).env_remove("MONTY_PATH");
        c
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let out = self.command(args).output().unwrap();
        let text = |b| String::from_utf8(b).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    }

    /// Each reply to these lines, from one process.
    fn lines(&self, lines: &[String]) -> Vec<Value> {
        let mut child =
            self.command(&["mentat"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let text = lines.join("\n") + "\n";
        let writer = std::thread::spawn(move || input.write_all(text.as_bytes()));
        let out = child.wait_with_output().unwrap();
        writer.join().unwrap().unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        out.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[track_caller]
    fn ask(&self, request: Value) -> Value {
        let replies = self.lines(&[request.to_string()]);
        assert_eq!(replies.len(), 1);
        replies.into_iter().next().unwrap()
    }

    #[track_caller]
    fn refused(&self, request: Value) -> String {
        let reply = self.ask(request);
        assert_eq!(reply["ok"], false, "{reply}");
        reply["error"]["code"].as_str().unwrap().to_string()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

/// How `before` became `after`, as the name and the kind of each change.
#[track_caller]
fn changes(before: &str, after: &str) -> Vec<(String, String)> {
    let asked = json!({"ask": "changed-since", "before": {"source": before}, "after": {"source": after}});
    let reply = Project::new(&[]).ask(asked);
    assert_eq!(reply["ok"], true, "{reply}");
    let name = |c: &Value| c["after"].as_str().or(c["before"].as_str()).unwrap().to_string();
    let of = |c: &Value| (name(c), c["change"].as_str().unwrap().to_string());
    reply["definitions"].as_array().unwrap().iter().map(of).collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn expressions(reply: &Value, key: &str) -> Vec<String> {
    let all = reply[key].as_array().unwrap_or_else(|| panic!("{reply}"));
    all.iter().map(|c| c["expression"].as_str().unwrap().to_string()).collect()
}

// ── against the reference ──────────────────────────────────────────────

/// Where the answers part on purpose. `docs/mentat.md` says why.
const DIFFERENT: &[(&str, &str)] = &[
    ("fits a sum", "/candidates"),
    ("fits a number", "/candidates"),
    ("fits an optional", "/candidates"),
    ("fits a column", "/candidates"),
    ("holes in every place", "/holes/25/definition"),
    ("holes in every place", "/holes/26/definition"),
    ("holes in every place", "/holes/27/definition"),
    ("surface", "/definitions/2/type"),
    ("spelling", "/definitions/0/change"),
    ("a changed type", "/definitions/0/change"),
    ("a changed name", "/definitions/0/change"),
    ("a swap", "/definitions/0/change"),
    ("impact in one file", "/diff/1/change"),
    ("source that does not parse", "/error/message"),
    ("an unknown query", "/error/details/queries"),
];

/// Everything the reference said that is missing or different in `new`. More
/// fields than it had are allowed.
fn compare(old: &Value, new: &Value, at: &str, out: &mut Vec<String>) {
    // The algorithm behind these belongs to a version of the protocol.
    if ["/protocol", "/structure", "/interface", "/closure"].iter().any(|k| at.ends_with(k)) {
        assert!(new.is_string(), "{at}");
        return;
    }
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => {
            let none = Value::Null;
            old.iter().for_each(|(k, v)| compare(v, new.get(k).unwrap_or(&none), &format!("{at}/{k}"), out));
        }
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            // Fields come in the order they were written here, and in
            // alphabetical order there.
            let sorted = |items: &[Value]| {
                let mut items = items.to_vec();
                if at.ends_with("/fields") {
                    items.sort_by_key(|f| f["name"].to_string());
                }
                items
            };
            let (old, new) = (sorted(old), sorted(new));
            old.iter().zip(&new).enumerate().for_each(|(i, (a, b))| compare(a, b, &format!("{at}/{i}"), out));
        }
        _ if old == new => {}
        _ => out.push(at.to_string()),
    }
}

#[test]
fn the_answers_are_the_ones_the_reference_gives() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("mentat/reference.json")).unwrap();
    assert!(cases.len() > 35);
    let mut wrong = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let none = Map::new();
        let files = case["files"].as_object().unwrap_or(&none);
        let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), t.as_str().unwrap())).collect();
        let answer = Project::new(&files).ask(case["request"].clone());
        let mut found = Vec::new();
        compare(&case["answer"], &answer, "", &mut found);
        let expected: Vec<&str> = DIFFERENT.iter().filter(|(n, _)| *n == name).map(|(_, at)| *at).collect();
        if found != expected {
            wrong.push(format!("{name}: {found:?}, not {expected:?}\n  {answer}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// ── holes ──────────────────────────────────────────────────────────────

const LAB: &str = "\
type Sample = {t: num[s], n: num}

service Counter {
  fn count(at: num[s]) -> num
}

layer Steady(rate: num): Counter {
  let offset: num = ?
  fn count(at: num[s]) -> num { return offset + ? }
}

fn reading(at: num[s]) -> Sample { return {t: at, n: ?} }

fn readings(times: num[s][]) -> Table[Sample] { return ? }

fn quiet(at: num[s]) -> num needs {} { return ? }
";

#[test]
fn a_hole_in_a_layer_has_an_address() {
    let p = Project::new(&[("main.mt", LAB)]);
    let reply = p.ask(json!({"ask": "holes"}));
    let at: Vec<&str> = reply["holes"].as_array().unwrap().iter().map(|h| h["address"].as_str().unwrap()).collect();
    assert_eq!(at, [
        "Steady/state/0/value",
        "Steady/ops/0/body/0/value/right",
        "reading/body/0/value/fields/1/1",
        "readings/body/0/value",
        "quiet/body/0/value",
    ]);
}

#[test]
fn what_fits_a_hole_checks_there() {
    let p = Project::new(&[("main.mt", LAB)]);
    let fits = |at: &str| expressions(&p.ask(json!({"ask": "fits", "at": at})), "candidates");
    assert_eq!(fits("Steady/state"), ["rate"]);
    assert_eq!(fits("reading"), ["quiet(at)", "Counter.count(at)"]);
    assert_eq!(fits("readings"), ["Table(times.map(reading))"]);
    // `quiet` says it reaches nothing, so an operation of a service is out.
    assert!(fits("quiet").iter().all(|e| !e.contains("Counter")), "{:?}", fits("quiet"));
}

#[test]
fn a_unit_is_part_of_what_fits() {
    let source = "fn f(far: num[m], took: num[s], n: num) -> num[s] { return ? }\n";
    let reply = Project::new(&[("main.mt", source)]).ask(json!({"ask": "fits"}));
    assert_eq!(expressions(&reply, "candidates"), ["took"]);
    assert_eq!(reply["type_data"]["unit"], "s");
}

#[test]
fn arithmetic_is_offered_where_the_units_work_out() {
    let source = "type Run = {far: num[m] where it > 0, took: num[s]}\nfn f(r: Run) -> num[m/s] { return ? }\n\
                  fn g(k: num[1/s]) -> num[s] { return ? }\nfn h(a: num, b: num) -> num { return ? }\n";
    let p = Project::new(&[("main.mt", source)]);
    let fits = |at: &str| expressions(&p.ask(json!({"ask": "fits", "at": at})), "candidates");
    assert_eq!(fits("f"), ["r.far / r.took"]);
    assert_eq!(fits("g"), ["1 / k"]);
    assert_eq!(fits("h"), ["a", "b"]);
}

#[test]
fn a_hole_for_a_condition_wants_a_bool() {
    let source = "fn f(x: num) -> num {\n  if ? { return 1 }\n  return x\n}\n";
    let reply = Project::new(&[("main.mt", source)]).ask(json!({"ask": "type-at"}));
    assert_eq!(reply["required"], "bool");
}

#[test]
fn a_hole_names_what_is_in_scope() {
    let source = "let top = 1\nfn f(x: num) -> num {\n  let y = \"a\"\n  return ?\n}\n";
    let reply = Project::new(&[("main.mt", source)]).ask(json!({"ask": "type-at"}));
    assert_eq!(reply["scope"], json!([{"name": "y", "type": "str"}, {"name": "x", "type": "num"}]));
}

#[test]
fn holes_are_filled_in_memory() {
    let p = Project::new(&[("main.mt", LAB)]);
    let fill = json!({"Steady/state": "rate", "Steady/ops": "1", "reading": "at", "readings": "Table([])", "quiet": "0"});
    let reply = p.ask(json!({"ask": "check", "fill": fill}));
    assert_eq!(reply["holes"], json!([]));
    let wrong = reply["diagnostics"].as_array().unwrap();
    assert_eq!(wrong.len(), 1, "{reply}");
    assert_eq!(wrong[0]["definition"], "reading");
    assert!(reply["text"].as_str().unwrap().contains("let offset: num = rate\n"));
    assert_eq!(std::fs::read_to_string(p.0.join("main.mt")).unwrap(), LAB);
    assert_eq!(p.refused(json!({"ask": "check", "fill": {"nope": "1"}})), "unknown-hole");
}

// ── fingerprints ───────────────────────────────────────────────────────

const CLOCKED: &str = "\
service Tick {
  fn now() -> num
}
fn work(x: num) -> num { return x }
fn over(x: num) -> num { return work(x) }
";

#[test]
fn a_new_need_is_a_change_of_interface_all_the_way_up() {
    let after = CLOCKED.replace("return x }", "return x + Tick.now() }");
    assert_eq!(changes(CLOCKED, &after), pairs(&[("over", "interface"), ("work", "interface")]));
}

#[test]
fn what_a_caller_can_notice_is_interface() {
    let interface = |before: &str, after: &str, name: &str| {
        assert!(changes(before, after).contains(&(name.into(), "interface".into())), "{before} {after}");
    };
    interface("type A = {x: num[m]}", "type A = {x: num[s]}", "A");
    interface("type A = {x: num, y: num where it > 0}", "type A = {x: num, y: num where it > x}", "A");
    interface("service S { fn f(x: num) -> num }", "service S { fn f(y: num) -> num }", "S");
    interface("service S { fn f() -> num }", "service S { fn f() -> str }", "S");
    // Any argument may be given by name.
    interface("fn f(x: num) -> num { return x }", "fn f(y: num) -> num { return y }", "f");
    interface("fn f(x: num) -> num { return 1 }", "fn f(x: num = 1) -> num { return 1 }", "f");
    interface("@derive(Row)\ntype A = {x: num}", "type A = {x: num}", "A");
}

#[test]
fn a_local_name_or_a_comment_is_spelling() {
    let before = "fn f(x: num) -> num {\n  let y = x + 1\n  return y\n}\n";
    let after = "# Said better.\nfn f(x: num) -> num {\n  let next = x + 1\n  return next\n}\n";
    assert_eq!(changes(before, after), pairs(&[("f", "spelling")]));
}

#[test]
fn functions_that_call_each_other_are_told_apart() {
    let source = |n: u32| {
        format!(
            "fn even(n: num) -> bool {{ return if n == 0 {{ true }} else {{ odd(n - 1) }} }}\n\
             fn odd(n: num) -> bool {{ return if n == {n} {{ false }} else {{ even(n - 1) }} }}\n"
        )
    };
    assert_eq!(changes(&source(0), &source(1)), pairs(&[("even", "dependency"), ("odd", "implementation")]));
}

#[test]
fn a_change_to_a_test_or_a_statement_is_not_silent() {
    let ask = |before: &str, after: &str| {
        Project::new(&[]).ask(json!({"ask": "changed-since", "before": {"source": before}, "after": {"source": after}}))
    };
    let reply = ask("test \"a\" { assert 1 == 1 }", "test \"a\" { assert 2 == 2 }");
    assert_eq!(reply["tests"], json!([{"name": "a", "change": "implementation"}]));
    assert_eq!(ask("print(1)", "print(2)")["statements_changed"], true);
}

// ── projects ───────────────────────────────────────────────────────────

#[test]
fn an_impact_reaches_other_files_without_a_write() {
    let main = "use \"./rates\"\nfn bill(x: num) -> num { return rates.fee(x) }\ntest \"bill\" { assert bill(10) == 1 }\n";
    let p = Project::new(&[("rates.mt", "fn fee(x: num) -> num { return x * 0.1 }\n"), ("main.mt", main)]);
    let edit = json!({"ask": "impact", "path": "rates.mt", "source": "fn charge(x: num) -> num { return x * 0.1 }\n"});
    let reply = p.ask(edit);
    assert_eq!(reply["interface_changes"], json!(["charge"]));
    let found = &reply["diagnostics"][0];
    assert_eq!((&found["path"], &found["definition"]), (&json!("main.mt"), &json!("bill")), "{reply}");
    let used = p.ask(json!({"ask": "dependents", "path": "rates.mt", "of": "fee", "transitive": true}));
    assert_eq!(used["dependents"], json!(["main.mt::bill"]));
    assert_eq!(used["tests"], json!([{"path": "main.mt", "test": "bill"}]));
}

#[test]
fn a_warm_mentat_notices_a_file_that_changed() {
    let p = Project::new(&[("rates.mt", "let r = 1\n"), ("main.mt", "use \"./rates\"\nlet a = rates.r\n")]);
    let mut child = p.command(&["mentat"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut ask = || {
        input.write_all(b"{\"ask\":\"surface\"}\n").unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut output, &mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        reply["definitions"][0]["type"].clone()
    };
    assert_eq!(ask(), "num");
    p.write("rates.mt", "let r = \"one\"\n");
    assert_eq!(ask(), "str");
    drop(input);
    child.wait().unwrap();
}

#[test]
fn a_package_has_a_surface() {
    let reply = Project::new(&[]).ask(json!({"ask": "surface", "package": "stats"}));
    let all = reply["definitions"].as_array().unwrap();
    assert!(all.iter().any(|d| d["name"] == "mean" && d["doc"].is_string()), "{reply}");
}

// ── limits ─────────────────────────────────────────────────────────────

#[test]
fn nothing_outside_the_root_is_read() {
    let p = Project::new(&[("main.mt", "let a = 1\n"), ("in/b.mt", "use \"../../secret\"\nlet a = secret.key\n")]);
    std::fs::write(p.0.parent().unwrap().join("secret.mt"), "let key = \"hunter\"\n").unwrap();
    std::os::unix::fs::symlink("../secret.mt", p.0.join("link.mt")).unwrap();
    std::os::unix::fs::symlink("..", p.0.join("up")).unwrap();
    for path in ["../secret.mt", "/etc/passwd", "link.mt", "up/secret.mt", "in/../../secret.mt", "up/new.mt"] {
        let request = json!({"ask": "surface", "path": path});
        assert_eq!(p.refused(request), "outside-root", "{path}");
    }
    for (path, source) in [
        ("in/b.mt", None),
        ("a.mt", Some("use \"../secret\"\nlet a = secret.key\n")),
        ("a.mt", Some("use \"./link\"\nlet a = link.key\n")),
    ] {
        let mut request = json!({"ask": "check", "path": path});
        source.iter().for_each(|s| request["source"] = (*s).into());
        let reply = p.ask(request);
        let first = reply["diagnostics"][0]["message"].as_str().unwrap_or_default();
        assert!(first.contains("outside the project root"), "{reply}");
        assert!(!reply.to_string().contains("hunter"));
    }
    let project = p.ask(json!({"ask": "dependents", "of": "a"}));
    assert!(!project.to_string().contains("link.mt"));
}

#[test]
fn a_pipe_is_not_a_source_file() {
    let p = Project::new(&[]);
    assert!(Command::new("mkfifo").arg(p.0.join("main.mt")).status().unwrap().success());
    assert_eq!(p.refused(json!({"ask": "holes"})), "source-read");
    assert_eq!(p.ask(json!({"ask": "check", "source": "use \"./main\""}))["ok"], true);
}

#[test]
fn every_line_gets_one_line_back() {
    let deep = json!({"ask": "check", "source": format!("let a = {}", "(".repeat(100_000))}).to_string();
    let long = json!({"ask": "check", "source": "#".repeat(2 << 20)}).to_string();
    let endless = format!("{{\"ask\": \"{}\"}}", "a".repeat(5 << 20));
    let lines = ["{nope".to_string(), "[]".into(), String::new(), deep, long, endless, "{\"ask\":\"describe\"}".into()];
    let replies = Project::new(&[]).lines(&lines);
    let said: Vec<&str> = replies.iter().map(|r| r["error"]["code"].as_str().unwrap_or("ok")).collect();
    assert_eq!(said, ["malformed-json", "bad-request", "ok", "source-read", "bad-request", "ok"]);
}

#[test]
fn an_answer_keeps_to_its_budget() {
    let p = Project::new(&[("main.mt", LAB)]);
    let whole = p.ask(json!({"ask": "surface"}));
    let cut = p.ask(json!({"ask": "surface", "budget": 1200}));
    assert_eq!((&whole["complete"], &cut["complete"]), (&json!(true), &json!(false)));
    assert!(cut.to_string().len() <= 1200);
    let kept = cut["definitions"].as_array().unwrap();
    assert!(!kept.is_empty() && kept[..] == whole["definitions"].as_array().unwrap()[..kept.len()]);
}

#[test]
fn a_slip_in_a_request_is_named() {
    let p = Project::new(&[("main.mt", "fn mean(x: num) -> num { return x }\n")]);
    assert_eq!(p.ask(json!({"ask": "hash", "of": "maen"}))["error"]["details"]["nearest"], "mean");
    assert_eq!(p.ask(json!({"ask": "hole"}))["error"]["details"]["nearest"], "holes");
    let reply = p.ask(json!({"ask": "holes", "sorce": "let a = 1"}));
    assert!(reply["error"]["message"].as_str().unwrap().contains("'sorce'"), "{reply}");
}

// ── commands ───────────────────────────────────────────────────────────

#[test]
fn diff_says_what_changed_and_how_it_went() {
    let after = CLOCKED.replace("return x }", "return x + Tick.now() }");
    let p = Project::new(&[("a.mt", CLOCKED), ("b.mt", &after), ("bad.mt", "fn (")]);
    assert_eq!(p.run(&["diff", "a.mt", "a.mt"]), (Some(0), String::new(), String::new()));
    let (status, out, _) = p.run(&["diff", "a.mt", "b.mt"]);
    assert_eq!(status, Some(1));
    let work = "interface: work -> work\n  was fn(x: num) -> num\n  now fn(x: num) -> num needs { Tick }\n";
    assert!(out.contains(work), "{out}");
    let (status, out, _) = p.run(&["diff", "--json", "a.mt", "b.mt"]);
    let reply: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((status, &reply["ask"]), (Some(1), &json!("changed-since")));
    for other in ["bad.mt", "none.mt", "."] {
        let (status, _, err) = p.run(&["diff", "a.mt", other]);
        assert!(status == Some(2) && err.starts_with("error: "), "{err}");
    }
}

#[test]
fn ask_answers_once() {
    let p = Project::new(&[("sub/main.mt", "let a = 1\n")]);
    let (status, out, _) = p.run(&["ask", "{\"ask\":\"surface\"}", "sub"]);
    assert!(status == Some(0) && out.contains("\"protocol\":\"monty-mentat/2\""), "{out}");
    assert_eq!(p.run(&["ask", "{\"ask\":\"x\"}"]).0, Some(1));
    assert_eq!(p.run(&["ask", "{", "sub"]).0, Some(1));
    assert_eq!(p.run(&["ask", "{}", "nowhere"]).0, Some(2));
}

#[test]
fn a_file_that_cannot_be_read_is_named() {
    let p = Project::new(&[("main.mt", "fn f() -> num { return 1 }\n"), ("broken.mt", "fn (\n")]);
    for ask in [json!({"ask": "dependents", "of": "f"}), json!({"ask": "impact", "source": "fn f() -> num { return 2 }\n"})] {
        let reply = p.ask(ask);
        assert_eq!(reply["complete"], false);
        assert_eq!(reply["unread"][0]["path"], "broken.mt");
        assert!(reply["unread"][0]["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
    let reply = p.ask(json!({"ask": "impact", "path": "broken.mt", "source": "let x = 1\n"}));
    assert!(reply["error"]["message"].as_str().unwrap().starts_with("the file as saved: "), "{reply}");
}
