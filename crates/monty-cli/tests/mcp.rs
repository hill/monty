//! Drives `monty mcp` over a pipe, as an agent's client does.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    root: PathBuf,
    id: u64,
}

const SPIN: &str = "let n = 0\nwhile true { n = n + 1 }";

impl Client {
    fn new(files: &[(&str, &str)]) -> Client {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("monty-mcp-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        files.iter().for_each(|(name, text)| std::fs::write(root.join(name), text).unwrap());
        let mut child = Command::new(env!("CARGO_BIN_EXE_monty"))
            .arg("mcp")
            .current_dir(&root)
            .env("HOME", &root)
            .env_remove("MONTY_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let pipe = BufReader::new(child.stdout.take().unwrap());
        let (sender, output) = channel();
        std::thread::spawn(move || {
            for line in pipe.lines() {
                let line = line.unwrap();
                let message = serde_json::from_str(&line).unwrap_or_else(|_| panic!("not a message: {line}"));
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        Client { child, input, output, root, id: 0 }
    }

    fn legacy(version: &str) -> Client {
        let mut c = Client::new(&[]);
        let hello = json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}});
        assert_eq!(c.ask("initialize", hello)["result"]["protocolVersion"], version);
        c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }

    fn raw(&mut self, line: &str) {
        self.input.as_mut().unwrap().write_all(format!("{line}\n").as_bytes()).unwrap();
    }

    fn send(&mut self, message: Value) {
        self.raw(&message.to_string());
    }

    #[track_caller]
    fn next(&self) -> Value {
        self.output.recv_timeout(Duration::from_secs(60)).expect("the server says something")
    }

    fn start(&mut self, method: &str, params: Value) -> u64 {
        self.id += 1;
        let id = self.id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    #[track_caller]
    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.start(method, params);
        let reply = self.next();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    fn start_tool(&mut self, name: &str, arguments: Value) -> u64 {
        self.start("tools/call", modern(json!({"name": name, "arguments": arguments})))
    }

    #[track_caller]
    fn tool(&mut self, name: &str, arguments: Value) -> (bool, String) {
        let id = self.start_tool(name, arguments);
        let reply = self.next();
        assert_eq!(reply["id"], id, "{reply}");
        read(&reply)
    }

    #[track_caller]
    fn eval(&mut self, code: &str) -> (bool, String) {
        self.tool("monty_eval", json!({"code": code}))
    }

    /// Closes standard input and gives how the server ended and how long it
    /// took over it.
    fn end(&mut self) -> (Option<i32>, Duration) {
        self.input = None;
        let start = Instant::now();
        (self.child.wait().unwrap().code(), start.elapsed())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.input = None;
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn modern(mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    params
}

/// Whether a tool succeeded, and what it said.
#[track_caller]
fn read(reply: &Value) -> (bool, String) {
    let result = &reply["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{reply}")).to_string();
    (result["isError"] == false, text)
}

fn ok(text: &str) -> (bool, String) {
    (true, text.to_string())
}

// ── the protocol ───────────────────────────────────────────────────────

#[test]
fn a_current_client_needs_no_handshake() {
    let mut c = Client::new(&[]);
    let found = c.ask("server/discover", modern(json!({})));
    let result = &found["result"];
    assert_eq!(result["supportedVersions"][0], "2026-07-28");
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["cacheScope"], "public");
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "monty");
    let listed = c.ask("tools/list", modern(json!({})));
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["monty_ask", "monty_check", "monty_docs", "monty_eval", "monty_reset", "monty_test"]);
    assert!(listed["result"]["ttlMs"].is_u64());
    assert_eq!(c.ask("ping", modern(json!({})))["error"]["code"], -32601);
}

#[test]
fn an_older_client_is_answered_in_its_own_revision() {
    for version in ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"] {
        let mut c = Client::legacy(version);
        assert_eq!(c.ask("ping", json!({}))["result"], json!({}));
        let listed = c.ask("tools/list", json!({}));
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 6);
        assert!(listed["result"].get("resultType").is_none());
        let reply = c.ask("tools/call", json!({"name": "monty_eval", "arguments": {"code": "1 + 2"}}));
        assert_eq!(read(&reply), ok("3"));
    }
}

#[test]
fn a_revision_nobody_knows_is_negotiated() {
    let mut c = Client::new(&[]);
    let hello = json!({"protocolVersion": "1999-01-01", "capabilities": {}});
    assert_eq!(c.ask("initialize", hello)["result"]["protocolVersion"], "2025-11-25");
    let meta = json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2099-01-01"}});
    let refused = c.ask("tools/list", meta);
    assert_eq!(refused["error"]["code"], -32022);
    assert_eq!(refused["error"]["data"]["requested"], "2099-01-01");
    assert_eq!(refused["error"]["data"]["supported"][0], "2026-07-28");
    let bare = json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}});
    assert_eq!(c.ask("tools/list", bare)["error"]["code"], -32602);
}

#[test]
fn a_message_that_makes_no_sense_gets_the_error_json_rpc_gives_it() {
    let mut c = Client::new(&[]);
    for (line, id, code) in [
        ("{nope", json!(null), -32700),
        ("3", json!(null), -32600),
        ("[]", json!(null), -32600),
        (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, json!(null), -32600),
        (r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#, json!(null), -32600),
        (r#"{"id":"a","method":"ping"}"#, json!("a"), -32600),
        (r#"{"jsonrpc":"2.0","id":"a","method":7}"#, json!("a"), -32600),
        (r#"{"jsonrpc":"2.0","id":"a","method":"ping","params":[1]}"#, json!("a"), -32602),
        (r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#, json!("a"), -32602),
        (r#"{"jsonrpc":"2.0","id":"a","method":"initialize"}"#, json!("a"), -32602),
    ] {
        c.raw(line);
        let reply = c.next();
        assert_eq!((&reply["id"], &reply["error"]["code"]), (&id, &json!(code)), "{line} {reply}");
    }
    assert_eq!(c.ask("nope", modern(json!({})))["error"]["code"], -32601);
    assert_eq!(c.ask("tools/call", modern(json!({})))["error"]["code"], -32602);
    let unknown = c.ask("tools/call", modern(json!({"name": "rm"})));
    assert_eq!(unknown["error"], json!({"code": -32602, "message": "Unknown tool: rm"}));
}

#[test]
fn a_notification_and_a_reply_are_never_answered() {
    let mut c = Client::new(&[]);
    c.raw(r#"{"jsonrpc":"2.0","method":"nope"}"#);
    c.raw(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":99}}"#);
    c.raw(r#"{"jsonrpc":"2.0","id":5,"result":{}}"#);
    c.raw("");
    assert_eq!(c.ask("ping", json!({}))["result"], json!({}));
}

#[test]
fn a_batch_is_answered_as_one_where_the_revision_has_them() {
    let batch = r#"[{"jsonrpc":"2.0","id":"a","method":"ping"},{"jsonrpc":"2.0","method":"x"},
        {"jsonrpc":"2.0","id":"b","method":"tools/call","params":{"name":"monty_eval","arguments":{"code":"2 * 3"}}},7]"#;
    let batch = batch.replace('\n', "");
    let mut c = Client::legacy("2025-03-26");
    c.raw(&batch);
    let replies = c.next();
    let replies = replies.as_array().unwrap();
    assert_eq!(replies.len(), 3, "{replies:?}");
    assert_eq!(read(replies.iter().find(|r| r["id"] == "b").unwrap()), ok("6"));
    let mut c = Client::legacy("2025-06-18");
    c.raw(&batch);
    assert_eq!(c.next()["error"]["code"], -32600);
}

#[test]
fn a_subscription_is_acknowledged_and_ends_with_the_server() {
    let mut c = Client::new(&[]);
    let id = c.start("subscriptions/listen", modern(json!({"notifications": {}})));
    let ack = c.next();
    assert_eq!(ack["method"], "notifications/subscriptions/acknowledged");
    assert_eq!(ack["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], id);
    assert_eq!(c.end().0, Some(0));
    assert_eq!(c.next()["id"], id);
}

// ── tools ──────────────────────────────────────────────────────────────

#[test]
fn a_session_keeps_its_names_until_it_is_reset() {
    let mut c = Client::new(&[]);
    assert_eq!(c.eval("let a = 2"), ok("()"));
    assert_eq!(c.eval("print(\"hi\")\na * 3"), ok("hi\n6"));
    let (passed, text) = c.tool("monty_eval", json!({"code": "a", "session": "other"}));
    assert!(!passed && text.contains("unknown name 'a'"), "{text}");
    assert_eq!(c.tool("monty_reset", json!({})), ok("()"));
    assert!(!c.eval("a").0);
}

#[test]
fn what_a_program_writes_never_reaches_the_protocol() {
    let mut c = Client::new(&[]);
    let code = "use \"sys\"\nprint(\"{}\")\nsys.sh(\"echo stray; echo stray >&2; cat\").out";
    let (passed, text) = c.eval(code);
    assert!(passed && text.contains("stray"), "{text}");
    assert_eq!(c.eval("1"), ok("1"));
}

#[test]
fn an_entry_that_runs_too_long_stops_and_the_session_goes_on() {
    let mut c = Client::new(&[]);
    c.eval("let kept = 7");
    let (passed, text) = c.tool("monty_eval", json!({"code": SPIN, "timeout": 0.3}));
    assert!(!passed && text.contains("longer than 0.3s"), "{text}");
    assert_eq!(c.eval("kept"), ok("7"));
    let sleep = "use \"sys\"\nsys.sh(\"sleep 60\").code";
    let (passed, text) = c.tool("monty_eval", json!({"code": sleep, "timeout": 0.3}));
    assert!(!passed && text.contains("longer than 0.3s"), "{text}");
    assert_eq!(c.eval("1 + 1"), ok("2"));
}

#[test]
fn a_cancelled_call_stops_and_is_not_answered() {
    let mut c = Client::new(&[]);
    c.eval("let kept = 7");
    let id = c.start_tool("monty_eval", json!({"code": SPIN}));
    std::thread::sleep(Duration::from_millis(300));
    let waiting = c.start_tool("monty_eval", json!({"code": "kept"}));
    assert_eq!(c.ask("ping", json!({}))["result"], json!({}));
    let start = Instant::now();
    c.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}}));
    let reply = c.next();
    assert_eq!((&reply["id"], read(&reply)), (&json!(waiting), ok("7")));
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_program_that_ends_its_session_leaves_the_server_running() {
    let mut c = Client::new(&[]);
    let (passed, text) = c.eval("use \"sys\"\nsys.exit(3)");
    assert!(!passed && text.contains("status 3"), "{text}");
    assert_eq!(c.eval("1 + 1"), ok("2"));
}

#[test]
fn long_output_is_cut_in_the_middle() {
    let mut c = Client::new(&[]);
    let (passed, text) = c.eval("for i in range(20000) { print(\"line ${i}\") }");
    assert!(passed, "{text}");
    assert!(text.contains("characters left out") && text.len() < 50_000, "{}", text.len());
}

#[test]
fn arguments_are_checked_before_anything_runs() {
    let mut c = Client::new(&[]);
    for (tool, arguments, said) in [
        ("monty_eval", json!({}), "code must be a string"),
        ("monty_eval", json!({"code": "1", "timeout": -1}), "timeout is a number"),
        ("monty_eval", json!({"code": "1", "sesion": "a"}), "takes no 'sesion'"),
        ("monty_ask", json!({"request": "holes"}), "request must be an object"),
        ("monty_check", json!({}), "give a path or some source"),
        ("monty_docs", json!({"topic": "statz"}), "stats"),
    ] {
        let (passed, text) = c.tool(tool, arguments);
        assert!(!passed && text.contains(said), "{text}");
    }
}

#[test]
fn a_check_gives_every_mistake_and_hole() {
    let mut c = Client::new(&[("main.mt", "let a: num = 1\n")]);
    let source = "let a: num = \"x\"\nlet b: str = 2\nfn f(x: num) -> num { return ? }\n";
    let (passed, text) = c.tool("monty_check", json!({"source": source}));
    assert!(passed);
    assert_eq!(text.lines().filter(|l| l.contains(": error: ")).count(), 2, "{text}");
    assert!(text.contains("hole: num goes at f/body/0/value"), "{text}");
    assert_eq!(c.tool("monty_check", json!({"path": "main.mt"})), ok("no mistakes"));
    let (_, text) = c.tool("monty_check", json!({"source": "fn ("}));
    assert!(text.starts_with("snippet.mt:1: error: "), "{text}");
    assert!(!c.tool("monty_check", json!({"path": "../x.mt"})).0);
}

#[test]
fn tests_run_from_text_that_is_not_saved() {
    let mut c = Client::new(&[("lib.mt", "fn two() -> num { return 2 }\n")]);
    let source = "use \"./lib\"\ntest \"yes\" { assert lib.two() == 2 }\ntest \"no\" {\n  print(\"seen\")\n  assert lib.two() == 3\n}\n";
    let (passed, text) = c.tool("monty_test", json!({"source": source}));
    assert!(!passed && text.contains("failed: no") && text.contains("| seen") && text.ends_with("1 passed, 1 failed"), "{text}");
    assert_eq!(c.tool("monty_test", json!({"source": source, "filter": "yes"})), ok("1 passed"));
    let spin = format!("test \"long\" {{\n{SPIN}\n}}\n");
    let (passed, text) = c.tool("monty_test", json!({"source": spin, "timeout": 0.5}));
    assert!(!passed && text.contains("longer than 0.5s"), "{text}");
}

#[test]
fn a_question_goes_to_the_mentat() {
    let mut c = Client::new(&[("main.mt", "fn f(x: num) -> num { return ? }\n")]);
    let id = c.start_tool("monty_ask", json!({"request": {"ask": "fits"}}));
    let reply = c.next();
    assert_eq!(reply["id"], id);
    let answer = &reply["result"]["structuredContent"];
    assert_eq!(answer["candidates"][0]["expression"], "x");
    let text: Value = serde_json::from_str(&read(&reply).1).unwrap();
    assert_eq!(&text, answer);
    assert!(!c.tool("monty_ask", json!({"request": {"ask": "nope"}})).0);
}

#[test]
fn the_guide_and_the_packages_can_be_read() {
    let mut c = Client::new(&[]);
    let (_, all) = c.tool("monty_docs", json!({}));
    assert!(all.contains("units") && all.contains("sqlite"), "{all}");
    assert!(c.tool("monty_docs", json!({"topic": "units"})).1.starts_with("# Units"));
    let (_, one) = c.tool("monty_docs", json!({"topic": "stats.mean"}));
    assert!(one.starts_with("fn mean["), "{one}");
}

#[test]
fn a_client_that_leaves_ends_the_programs_it_started() {
    let mut c = Client::new(&[]);
    c.start_tool("monty_eval", json!({"code": SPIN}));
    std::thread::sleep(Duration::from_millis(300));
    let (status, took) = c.end();
    assert_eq!(status, Some(0));
    assert!(took < Duration::from_secs(12), "{took:?}");
}
