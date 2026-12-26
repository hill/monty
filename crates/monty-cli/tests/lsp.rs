//! Drives `monty lsp` over a pipe, as an editor does.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

struct Editor {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    root: PathBuf,
    id: u64,
}

impl Editor {
    /// A server that has heard nothing yet, in a folder of its own.
    fn silent(files: &[(&str, &str)]) -> Editor {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("monty-lsp-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        files.iter().for_each(|(name, text)| std::fs::write(root.join(name), text).unwrap());
        let mut child = Command::new(env!("CARGO_BIN_EXE_monty"))
            .arg("lsp")
            .current_dir(&root)
            .env("HOME", &root)
            .env_remove("MONTY_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let mut pipe = BufReader::new(child.stdout.take().unwrap());
        let (sender, output) = channel();
        std::thread::spawn(move || loop {
            let mut length = 0;
            loop {
                let mut line = String::new();
                if pipe.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                match line.trim().strip_prefix("Content-Length: ") {
                    Some(n) => length = n.parse().unwrap(),
                    None if line.trim().is_empty() => break,
                    None => {}
                }
            }
            let mut body = vec![0; length];
            pipe.read_exact(&mut body).unwrap();
            if sender.send(serde_json::from_slice(&body).unwrap()).is_err() {
                return;
            }
        });
        Editor { child, input, output, root, id: 0 }
    }

    fn new(files: &[(&str, &str)]) -> Editor {
        let mut e = Editor::silent(files);
        let folder = e.uri("");
        let found = e.ask("initialize", json!({"workspaceFolders": [{"uri": folder, "name": "a"}]}));
        assert_eq!(found["serverInfo"]["name"], "monty");
        e.tell("initialized", json!({}));
        e
    }

    fn uri(&self, name: &str) -> String {
        format!("file://{}/{name}", self.root.display()).trim_end_matches('/').to_string()
    }

    fn raw(&mut self, bytes: &[u8]) {
        let input = self.input.as_mut().unwrap();
        input.write_all(bytes).unwrap();
        input.flush().unwrap();
    }

    fn body(&mut self, body: &[u8]) {
        self.raw(&[format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes(), body].concat());
    }

    fn send(&mut self, message: Value) {
        self.body(message.to_string().as_bytes());
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    #[track_caller]
    fn next(&mut self) -> Value {
        self.output.recv_timeout(Duration::from_secs(60)).expect("the server says something")
    }

    #[track_caller]
    fn reply(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let message = self.next();
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    #[track_caller]
    fn ask(&mut self, method: &str, params: Value) -> Value {
        let reply = self.reply(method, params);
        assert!(reply.get("error").is_none(), "{method} {reply}");
        reply["result"].clone()
    }

    fn open(&mut self, name: &str, text: &str) {
        let uri = self.uri(name);
        self.tell("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": "monty", "version": 1, "text": text}}));
    }

    #[track_caller]
    fn diagnostics(&mut self, uri: &str) -> Vec<Value> {
        loop {
            let message = self.next();
            if message["method"] == "textDocument/publishDiagnostics" && message["params"]["uri"] == uri {
                return message["params"]["diagnostics"].as_array().unwrap().clone();
            }
        }
    }

    /// Opens `text` as main.mt and gives the position of the `§` in it.
    fn at(&mut self, text: &str) -> Value {
        let (before, after) = text.split_once('§').expect("a cursor");
        self.open("main.mt", &format!("{before}{after}"));
        let line = before.matches('\n').count();
        let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
        json!({"textDocument": {"uri": self.uri("main.mt")}, "position": {"line": line, "character": character}})
    }

    #[track_caller]
    fn hover(&mut self, text: &str) -> String {
        let at = self.at(text);
        self.ask("textDocument/hover", at)["contents"]["value"].as_str().unwrap_or_default().to_string()
    }

    /// The labels on offer, best first.
    #[track_caller]
    fn complete(&mut self, text: &str) -> Vec<String> {
        let at = self.at(text);
        let found = self.ask("textDocument/completion", at);
        let mut items: Vec<(&str, &str)> =
            found.as_array().unwrap().iter().map(|i| (i["sortText"].as_str().unwrap(), i["label"].as_str().unwrap())).collect();
        items.sort();
        items.into_iter().map(|(_, label)| label.to_string()).collect()
    }

    /// The first signature, and the parameter the cursor is on.
    #[track_caller]
    fn signature(&mut self, text: &str) -> Option<(String, u64)> {
        let at = self.at(text);
        let found = self.ask("textDocument/signatureHelp", at);
        let label = found["signatures"][0]["label"].as_str()?.to_string();
        Some((label, found["activeParameter"].as_u64().unwrap_or(99)))
    }

    /// The file and the text a definition leads to.
    #[track_caller]
    fn definition(&mut self, text: &str) -> Option<(String, u64, String)> {
        let at = self.at(text);
        let found = self.ask("textDocument/definition", at);
        let uri = found["uri"].as_str()?;
        let name = uri.rsplit('/').next().unwrap().to_string();
        let source = if name == "main.mt" { text.replace('§', "") } else { std::fs::read_to_string(self.root.join(&name)).unwrap() };
        let line = found["range"]["start"]["line"].as_u64().unwrap();
        let of = |end: &str| found["range"][end]["character"].as_u64().unwrap() as usize;
        let units: Vec<u16> = source.lines().nth(line as usize).unwrap().encode_utf16().collect();
        Some((name, line, String::from_utf16(&units[of("start")..of("end")]).unwrap()))
    }

    /// Renames what is at the cursor. Gives every file after the edits, or
    /// why there are none.
    #[track_caller]
    fn rename(&mut self, text: &str, new: &str) -> Result<Vec<(String, String)>, String> {
        let mut at = self.at(text);
        at["newName"] = json!(new);
        let reply = self.reply("textDocument/rename", at);
        if let Some(message) = reply["error"]["message"].as_str() {
            assert_eq!(reply["error"]["code"], -32803);
            return Err(message.to_string());
        }
        let changes = reply["result"]["changes"].as_object().unwrap().clone();
        let edited = changes.into_iter().map(|(uri, edits)| {
            let name = uri.rsplit('/').next().unwrap().to_string();
            let source = if name == "main.mt" { text.replace('§', "") } else { std::fs::read_to_string(self.root.join(&name)).unwrap() };
            (name, applied(&source, edits.as_array().unwrap()))
        });
        Ok(edited.collect())
    }

    /// Closes the pipe and gives the exit status and what was said on the way.
    fn leave(mut self) -> (Option<i32>, String) {
        self.input = None;
        let status = self.child.wait().unwrap();
        let mut said = String::new();
        self.child.stderr.take().unwrap().read_to_string(&mut said).unwrap();
        (status.code(), said)
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.input = None;
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn applied(source: &str, edits: &[Value]) -> String {
    let mut lines: Vec<Vec<u16>> = source.split('\n').map(|l| l.encode_utf16().collect()).collect();
    let mut edits: Vec<(usize, usize, usize, &str)> = edits
        .iter()
        .map(|e| {
            let n = |end: &str, part: &str| e["range"][end][part].as_u64().unwrap() as usize;
            assert_eq!(n("start", "line"), n("end", "line"));
            (n("start", "line"), n("start", "character"), n("end", "character"), e["newText"].as_str().unwrap())
        })
        .collect();
    edits.sort();
    for (line, from, to, text) in edits.into_iter().rev() {
        lines[line].splice(from..to, text.encode_utf16());
    }
    lines.iter().map(|l| String::from_utf16(l).unwrap()).collect::<Vec<_>>().join("\n")
}

const SHOP: &str = r#"use "sqlite"

## Someone who buys.
type User = {id: num, name: str}

@derive(Row)
type Order = {id: num?, sku: str}

service Users default Staff {
  ## The user with this id.
  fn find(id: num) -> User?
}

layer Staff: Users {
  let all = [{id: 1, name: "Ada"}] as User[]
  fn find(id: num) -> User? => all[0]
}

## Says hello.
fn greet(id: num, loud: bool = false) -> str {
  let user = Users.find(id)
  return if user == missing { "" } else { user.name }
}

fn speed(d: num[m], t: num[s]) -> num[m/s] => d / t

let trips = Table([{route: "A", km: 3}])
"#;

/// SHOP, with a cursor before the first `needle` after `after`.
fn shop(after: &str, needle: &str) -> String {
    let start = SHOP.find(after).unwrap();
    let at = start + SHOP[start..].find(needle).unwrap();
    format!("{}§{}", &SHOP[..at], &SHOP[at..])
}

// ── the protocol ───────────────────────────────────────────────────────

/// A session kept as it crossed the pipe. `>` went to the server and `<` came
/// back.
#[test]
fn a_recorded_session_replays() {
    let recording = include_str!("lsp/session.jsonl");
    let mut e = Editor::silent(&[]);
    let root = e.root.display().to_string();
    for (n, line) in recording.lines().enumerate() {
        let line_now = line[2..].replace("$ROOT", &root).replace("$VERSION", env!("CARGO_PKG_VERSION"));
        let message: Value = serde_json::from_str(&line_now).unwrap();
        match &line[..1] {
            ">" => e.send(message),
            _ => assert_eq!(e.next(), message, "line {}", n + 1),
        }
    }
    let (code, said) = e.leave();
    assert_eq!((code, said.as_str()), (Some(0), ""));
}

#[test]
fn malformed_input_is_answered_and_survived() {
    let mut e = Editor::silent(&[]);
    let refused = |e: &mut Editor, code: i64, id: Value| {
        let message = e.next();
        assert_eq!((&message["error"]["code"], &message["id"]), (&json!(code), &id), "{message}");
    };
    e.send(json!({"jsonrpc": "2.0", "id": 1, "method": "textDocument/hover", "params": {}}));
    refused(&mut e, -32002, json!(1));
    e.body(b"{\"jsonrpc\": ");
    refused(&mut e, -32700, Value::Null);
    e.body(b"\xff\xfe{}");
    refused(&mut e, -32700, Value::Null);
    e.body(b"");
    refused(&mut e, -32700, Value::Null);
    let deep = "[".repeat(100_000);
    e.body(deep.as_bytes());
    refused(&mut e, -32700, Value::Null);
    for body in ["[]", "7", "null", "{}", "{\"id\": 5}", "{\"method\": 3, \"id\": 5}"] {
        e.body(body.as_bytes());
        refused(&mut e, -32600, if body.contains('5') { json!(5) } else { Value::Null });
    }
    e.send(json!({"id": 9, "result": null}));
    e.raw(b"Content-Length: soon\r\n\r\nNonsense\r\n\r\n");
    e.raw(b"X-Other: 1\r\n\r\n");
    e.raw(b"content-length:   40\r\nContent-Type: a\r\n\r\n");
    e.raw(b"{\"id\":\"x\",\"method\":\"nope\",\"params\":null}");
    refused(&mut e, -32002, json!("x"));

    let folder = e.uri("");
    e.ask("initialize", json!({"rootUri": folder}));
    let code = |e: &mut Editor, method: &str, params: Value| e.reply(method, params)["error"]["code"].clone();
    assert_eq!(code(&mut e, "nope", json!({})), -32601);
    assert_eq!(code(&mut e, "textDocument/hover", json!(null)), -32602);
    assert_eq!(code(&mut e, "textDocument/hover", json!([1])), -32602);
    assert_eq!(code(&mut e, "textDocument/hover", json!({"textDocument": {"uri": "file:///gone"}})), -32602);
    let odd = [
        ("textDocument/didOpen", json!({})),
        ("textDocument/didOpen", json!({"textDocument": {"uri": 3, "text": 4}})),
        ("textDocument/didChange", json!({"textDocument": {"uri": "file:///gone"}, "contentChanges": [{"text": "a"}]})),
        ("notebookDocument/didChange", json!({"notebookDocument": {"uri": "a"}, "change": 3})),
        ("notebookDocument/didOpen", json!({"notebookDocument": {"uri": "a", "cells": [1, {}]}, "cellTextDocuments": 4})),
        ("$/cancelRequest", json!({"id": 1})),
        ("nope", json!(null)),
    ];
    odd.into_iter().for_each(|(method, params)| e.tell(method, params));
    e.open("main.mt", "let a = 1\n");
    let uri = e.uri("main.mt");
    for position in [json!(null), json!({"line": -1, "character": 0}), json!({"line": "a"})] {
        assert_eq!(code(&mut e, "textDocument/hover", json!({"textDocument": {"uri": uri}, "position": position})), -32602);
    }
    let far = json!({"textDocument": {"uri": uri}, "position": {"line": 4_000_000_000u64, "character": 4_000_000_000u64}});
    assert_eq!(e.ask("textDocument/hover", far.clone()), Value::Null);
    assert_eq!(code(&mut e, "textDocument/prepareRename", far), -32803);
    let backwards = json!({"start": {"line": 0, "character": 5}, "end": {"line": 0, "character": 1}});
    e.tell("textDocument/didChange", json!({"textDocument": {"uri": uri}, "contentChanges": [{"range": backwards, "text": "x"}, {}, 3]}));
    let at = json!({"textDocument": {"uri": uri}, "position": {"line": 0, "character": 4}});
    assert_eq!(e.ask("textDocument/hover", at)["contents"]["value"], "```monty\na: num\n```");
    // A body that stops short is the end of the stream.
    e.raw(b"Content-Length: 99999999999\r\n\r\n{");
    let (status, said) = e.leave();
    assert_eq!((status, said.as_str()), (Some(1), ""));
}

#[test]
fn a_cursor_anywhere_in_any_prefix_is_answered() {
    let mut e = Editor::new(&[]);
    let chars: Vec<char> = SHOP.chars().collect();
    let methods = ["hover", "definition", "completion", "signatureHelp", "documentSymbol", "formatting", "rename", "semanticTokens/full"];
    for end in (0..=chars.len()).step_by(23) {
        let text: String = chars[..end].iter().collect();
        let mut at = e.at(&format!("{text}§"));
        at["newName"] = json!("other");
        for method in methods {
            let reply = e.reply(&format!("textDocument/{method}"), at.clone());
            assert_ne!(reply["error"]["code"], -32603, "{method} after {text:?}");
        }
    }
}

// ── diagnostics ────────────────────────────────────────────────────────

#[test]
fn diagnostics_follow_the_text() {
    let mut e = Editor::new(&[]);
    let uri = e.uri("main.mt");
    e.open("main.mt", "let é𝕏 = 1\nlet b = \"𝕏\" + nope\n");
    let found = e.diagnostics(&uri);
    assert_eq!(found[0]["message"], "unknown name 'nope'");
    assert_eq!(found[0]["severity"], 1);
    // Columns count UTF-16 units, and 𝕏 is two of them.
    assert_eq!(found[0]["range"], json!({"start": {"line": 1, "character": 15}, "end": {"line": 1, "character": 19}}));
    let edit = json!([{"range": found[0]["range"], "text": "\"!\""}]);
    e.tell("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": edit}));
    assert_eq!(e.diagnostics(&uri), Vec::<Value>::new());

    e.open("main.mt", "let a: num = ?\n");
    let hole = e.diagnostics(&uri);
    assert_eq!((&hole[0]["severity"], hole.len()), (&json!(3), 1));
    e.open("main.mt", "fn f( {\n");
    let broken = e.diagnostics(&uri);
    assert_eq!(broken[0]["range"], json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 7}}));
    e.tell("textDocument/didClose", json!({"textDocument": {"uri": uri}}));
    assert_eq!(e.diagnostics(&uri), Vec::<Value>::new());
}

#[test]
fn an_unsaved_file_is_what_its_importers_see() {
    let mut e = Editor::new(&[("lib.mt", "fn f() -> num => 1\n")]);
    let uri = e.uri("main.mt");
    e.open("main.mt", "use \"./lib\"\nlib.g()\n");
    assert_eq!(e.diagnostics(&uri).len(), 1);
    e.open("lib.mt", "fn g() -> num => 1\n");
    assert_eq!(e.diagnostics(&uri).len(), 0);
}

#[test]
fn the_cells_of_a_notebook_are_one_program() {
    let mut e = Editor::new(&[]);
    let cell = |n: u32| format!("vscode-notebook-cell:/a.mt#{n}");
    let document = |n: u32, text: &str| json!({"uri": cell(n), "languageId": "monty", "version": 1, "text": text});
    let entry = |n: u32, kind: u32| json!({"kind": kind, "document": cell(n)});
    e.tell(
        "notebookDocument/didOpen",
        json!({
            "notebookDocument": {"uri": e.uri("a.mt"), "notebookType": "monty-notebook", "version": 1, "cells": [entry(1, 2), entry(2, 1), entry(3, 2)]},
            "cellTextDocuments": [document(1, "let base = 1"), document(2, "# Words, not code"), document(3, "let more = base + nope")],
        }),
    );
    assert_eq!(e.diagnostics(&cell(1)), Vec::<Value>::new());
    let found = e.diagnostics(&cell(3));
    assert_eq!(found[0]["range"]["start"], json!({"line": 0, "character": 18}));
    let at = json!({"textDocument": {"uri": cell(3)}, "position": {"line": 0, "character": 12}});
    let definition = e.ask("textDocument/definition", at.clone());
    assert_eq!((&definition["uri"], &definition["range"]["start"]), (&json!(cell(1)), &json!({"line": 0, "character": 4})));

    let array = json!({"start": 2, "deleteCount": 1, "cells": [entry(4, 2)]});
    let structure = json!({"array": array, "didOpen": [document(4, "let last = base")], "didClose": [{"uri": cell(3)}]});
    let text = json!([{"document": {"uri": cell(1)}, "changes": [{"text": "let base = \"a\""}]}]);
    let change = json!({"cells": {"structure": structure, "textContent": text}});
    e.tell("notebookDocument/didChange", json!({"notebookDocument": {"uri": e.uri("a.mt"), "version": 2}, "change": change}));
    let at = json!({"textDocument": {"uri": cell(4)}, "position": {"line": 0, "character": 5}});
    assert_eq!(e.ask("textDocument/hover", at.clone())["contents"]["value"], "```monty\nlast: str\n```");
    let edit = e.ask("textDocument/rename", json!({"textDocument": at["textDocument"], "position": {"line": 0, "character": 12}, "newName": "first"}));
    assert_eq!(edit["changes"].as_object().unwrap().keys().collect::<Vec<_>>(), [&cell(1), &cell(4)]);
}

// ── hover and definition ───────────────────────────────────────────────

#[test]
fn hover_shows_units_needs_and_docs() {
    let mut e = Editor::new(&[]);
    let mut shows = |text: &str, want: &str| assert_eq!(e.hover(text), want, "{text}");
    shows(&shop("fn greet", "greet"), "```monty\nfn greet(id: num, loud: bool = false) -> str needs { Users }\n```\n\nSays hello.");
    shows(&shop("fn speed", "speed"), "```monty\nfn speed(d: num[m], t: num[s]) -> num[m/s]\n```");
    shows(&shop("fn speed", "t: num"), "```monty\nt: num[s]\n```");
    shows(&shop("layer Staff", "Users"), "```monty\nservice Users {\n  fn find(id: num) -> User?\n}\n```");
    shows(&shop("let user", "find"), "```monty\nfn find(id: num) -> User?\n```\n\nThe user with this id.");
    shows(&shop("let user", "user"), "```monty\nuser: User?\n```");
    shows(&shop("-> User?", "User"), "```monty\ntype User = {id: num, name: str}\n```\n\nSomeone who buys.");
    shows(&shop("let trips", "trips"), "```monty\ntrips: Table[{route: str, km: num}]\n```");
    shows(&format!("{SHOP}let k = trips.§km\n"), "```monty\nkm: Column[num]\n```");
    shows(&format!("{SHOP}let k = trips.km.§sum()\n"), "```monty\nColumn[num].sum() -> num\n```\n\nadded up, 0 when empty");
    shows("fn f(p: str) -> str needs { §Clock } => p\n", "```monty\nservice Clock {\n  fn now() -> num\n  fn sleep(time: dur) -> nil\n}\n```\n\nThe time, in seconds since 1970.");
    shows("let a = 1 # §let\n", "");
    shows("let a = \"§len\"\n", "");
    for (text, part) in [
        (shop("@derive", "Row"), "SQLite"),
        (shop("@derive", "derive"), "monty expand"),
        (format!("{SHOP}Order.§insert"), "fn insert(db: sqlite.Db, row: Order) -> Order"),
        (format!("{SHOP}sqlite.§memory()"), "fn memory() -> Db"),
        ("print(§len(\"a\"))".to_string(), "How many elements"),
        ("let a = 1 §?? 2".to_string(), "fallback"),
        ("let a = 2 §to 3".to_string(), "90%"),
    ] {
        let said = e.hover(&text);
        assert!(said.contains(part), "{text} {said}");
    }
}

#[test]
fn hover_outlives_a_syntax_error() {
    let mut e = Editor::new(&[]);
    e.hover(&shop("fn greet", "greet"));
    let broken = format!("{}\nlet = \n", shop("fn greet", "greet"));
    assert!(e.hover(&broken).contains("needs { Users }"));
    let wrong = format!("{}\nlet w = nope\n", shop("fn greet", "greet"));
    assert!(e.hover(&wrong).contains("needs { Users }"));
}

#[test]
fn definition_finds_the_declaration() {
    let lib = "\n## One.\nfn one() -> num => 1\ntype T = {a: num}\nservice S {\n  fn go() -> num\n}\n";
    let mut e = Editor::new(&[("lib.mt", lib)]);
    let mut leads = |text: String, want: Option<(&str, u64, &str)>| {
        let found = e.definition(&text);
        assert_eq!(found.as_ref().map(|(f, l, t)| (f.as_str(), *l, t.as_str())), want, "{text}");
    };
    leads(shop("let user", "id)"), Some(("main.mt", 19, "id")));
    leads(shop("let user", "Users"), Some(("main.mt", 8, "Users")));
    leads(shop("let user", "find"), Some(("main.mt", 10, "find")));
    leads(shop("default Staff", "Staff"), Some(("main.mt", 13, "Staff")));
    leads(format!("{SHOP}Users.find(1)?.§name"), Some(("main.mt", 3, "name")));
    leads(shop("else { user", "name"), Some(("main.mt", 3, "name")));
    leads(format!("{SHOP}Order.§insert"), Some(("main.mt", 5, "derive")));
    leads(format!("{SHOP}sqlite.§memory()"), None);
    leads("use \"./lib\"\nlib.§one()\n".into(), Some(("lib.mt", 2, "one")));
    leads("use \"./lib\"\nlet t: lib.§T = {a: 1}\n".into(), Some(("lib.mt", 3, "T")));
    leads("use \"./lib\"\nfn f() -> num => lib.S.§go()\n".into(), Some(("lib.mt", 5, "go")));
    leads("use \"./l§ib\"\n".into(), Some(("lib.mt", 0, "")));
}

// ── completion and signatures ──────────────────────────────────────────

#[test]
fn completion_after_a_dot_goes_by_type() {
    let mut e = Editor::new(&[("lib.mt", "type T = {a: num}\nfn one() -> num => 1\nfn _hidden() -> num => 1\n")]);
    let mut offers = |text: &str, want: &[&str]| {
        let found = e.complete(text);
        assert_eq!(&found[..want.len().min(found.len())], want, "{text}");
        found
    };
    offers(&format!("{SHOP}Users.§"), &["find"]);
    offers(&format!("{SHOP}Order.§"), &["all", "create", "delete", "find", "insert", "insert_all", "update", "where"]);
    offers(&format!("{SHOP}let u = Users.find(1)\nif u != missing {{\n  print(u.§\n"), &["id", "name"]);
    assert!(offers(&format!("{SHOP}trips.§"), &[]).contains(&"route".to_string()));
    let column = offers(&format!("{SHOP}trips.km.§"), &["cumsum", "list", "map", "max", "mean", "median", "min", "sd", "sum"]);
    assert!(!column.contains(&"any".to_string()));
    offers("use \"./lib\"\nlib.§", &["T", "one"]);
    offers("use \"./lib\"\nlet t: lib.§ = {a: 1}\n", &["T", "one"]);
    offers(&format!("{SHOP}Users.find(1)?.§"), &["id", "name"]);
    offers("Fs.§", &["exists", "files", "read", "read_bytes", "write"]);
    offers("let s = \"${\"a\".§}\"", &["chars", "contains"]);
    offers("fn f(n: num) -> str => \"a\"\n(1 |> f()).§", &["chars", "contains"]);
    offers("fn f(n: num) -> str => \"a\"\n1 |> f().§", &["chars", "contains"]);
    assert!(offers("use \"bio\"\nlet g = bio.dna(\"A\")\ng.rev§", &[]).contains(&"reverse_complement".to_string()));
    offers("for c in \"abc\".§\n\nfn f() -> num => 1\n", &["chars"]);
    assert!(offers("let n = 1.§", &[]).is_empty());
    assert!(offers("let n = \"a.§", &[]).is_empty());
}

#[test]
fn completion_elsewhere_offers_what_is_in_scope() {
    let mut e = Editor::new(&[]);
    assert_eq!(e.complete(&format!("{SHOP}greet(§"))[..2], ["id:", "loud:"]);
    assert_eq!(e.complete(&format!("{SHOP}greet(1, §"))[0], "loud:");
    assert!(!e.complete(&format!("{SHOP}greet(1, loud: tr§")).contains(&"loud:".to_string()));
    assert_eq!(e.complete("[1].sort(§")[..2], ["by:", "desc:"]);
    assert_eq!(e.complete("let a = \"x\"\nlet n = 1\nlet m: num = §\n")[0], "n");
    let inside = e.complete("fn f(inner: num) -> num {\n  let local = 1\n  return §\n}\n");
    assert_eq!(inside[..2], ["inner", "local"]);
    for name in ["f", "print", "Fs", "Table", "match", "provide", "num"] {
        assert!(inside.contains(&name.to_string()), "{name}");
    }
    assert_eq!(e.complete("@§"), ["delete", "derive", "get", "post", "put"]);
    assert_eq!(e.complete("@derive(§)\ntype T = {a: num}\n"), ["Args", "Csv", "Gen", "Row"]);
    assert_eq!(e.complete("@derive(§)\nservice T {\n}\n"), ["Cli", "Http"]);
    assert!(e.complete("# a §").is_empty());
}

#[test]
fn signature_help_marks_the_argument() {
    let mut e = Editor::new(&[]);
    let greet = "greet(id: num, loud: bool = false) -> str";
    let mut helps = |text: String, label: &str, active: u64| {
        assert_eq!(e.signature(&text), Some((label.to_string(), active)), "{text}");
    };
    helps(format!("{SHOP}greet(§"), greet, 0);
    helps(format!("{SHOP}greet([1, 2][0], §)"), greet, 1);
    helps(format!("{SHOP}greet(loud: §"), greet, 1);
    helps(format!("{SHOP}1 |> greet(§)"), greet, 1);
    helps(format!("{SHOP}Users.find(§"), "find(id: num) -> User?", 0);
    helps(format!("{SHOP}speed(1, §"), "speed(d: num[m], t: num[s]) -> num[m/s]", 1);
    helps("[1].map(§".into(), "T[].map(f: fn(T) -> U) -> U[]", 0);
    helps("let f = fn(a: num, b: str) => a\nf(1, §".into(), "f(a: num, b: str) -> num", 1);
    helps("service S {\n}\nlayer L(a: num): S {\n}\nprovide L(§) {\n}\n".into(), "L(a: num): S", 0);
    assert_eq!(e.signature("nope(§"), None);
    assert_eq!(e.signature("fn f(§"), None);
}

// ── documents ──────────────────────────────────────────────────────────

#[test]
fn symbols_nest_the_operations_of_a_service() {
    let mut e = Editor::new(&[]);
    let at = e.at(&format!("{SHOP}test \"a \\\"b\\\"\" {{\n  assert true\n}}\nlet {{x, y}} = {{x: 1, y: 2}}\n§"));
    let found = e.ask("textDocument/documentSymbol", at.clone());
    let names = |v: &Value| v.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(names(&found), ["User", "Order", "Users", "Staff", "greet", "speed", "trips", "a \"b\"", "x", "y"]);
    assert_eq!(names(&found[2]["children"]), ["find"]);
    assert_eq!(names(&found[3]["children"]), ["find"]);
    assert_eq!(found[2]["range"], json!({"start": {"line": 8, "character": 0}, "end": {"line": 11, "character": 1}}));
    assert_eq!(found[2]["selectionRange"], json!({"start": {"line": 8, "character": 8}, "end": {"line": 8, "character": 13}}));
    let tokens = e.ask("textDocument/semanticTokens/full", at);
    assert_eq!(tokens["data"].as_array().unwrap()[..10], [3, 5, 4, 0, 0, 3, 5, 5, 0, 0].map(|n| json!(n)));
}

#[test]
fn formatting_replaces_the_document() {
    let mut e = Editor::new(&[]);
    let mut format = |text: &str| {
        let at = e.at(&format!("{text}§"));
        e.ask("textDocument/formatting", at)
    };
    let whole = json!({"start": {"line": 0, "character": 0}, "end": {"line": 1, "character": 9}});
    assert_eq!(format("let  a=1\nlet  b=\"é\""), json!([{"range": {"start": whole["start"], "end": {"line": 1, "character": 10}}, "newText": "let a = 1\nlet b = \"é\"\n"}]));
    assert_eq!(format("let a = 1\n"), json!([]));
    assert_eq!(format("let a = \n"), Value::Null);
}

#[test]
fn rename_follows_every_mention() {
    let mut e = Editor::new(&[]);
    let mut renamed = |text: String, new: &str| e.rename(&text, new).map(|files| files[0].1.clone());
    let swap = |pairs: &[(&str, &str)]| pairs.iter().fold(SHOP.to_string(), |s, (a, b)| s.replace(a, b));
    assert_eq!(renamed(shop("service", "Users"), "People").unwrap(), swap(&[("Users", "People")]));
    assert_eq!(renamed(shop("layer", "Staff"), "Live").unwrap(), swap(&[("Staff", "Live")]));
    assert_eq!(renamed(shop("type User", "User"), "Buyer").unwrap(), swap(&[("User ", "Buyer "), ("User?", "Buyer?"), ("User[]", "Buyer[]")]));
    assert_eq!(renamed(shop("use", "\"sqlite").replace("use §\"sqlite\"", "use \"sqlite\"") + "sqlite§.memory()\n", "db").unwrap(), format!("{SHOP}db.memory()\n").replace("use \"sqlite\"", "use \"sqlite\" as db"));
    let call = "let w = \"${greet(1, loud: true)}\"\nlet r = {loud: 1}\n";
    assert_eq!(renamed(format!("{}{call}", shop("fn greet", "loud")), "noisy").unwrap(), format!("{}{}", swap(&[("loud", "noisy")]), call.replace("(1, loud", "(1, noisy")));
    let pattern = "let {name} = {name: 1}\nprint(name)\n";
    assert_eq!(renamed(pattern.replace("print(", "print(§"), "title").unwrap(), "let {name: title} = {name: 1}\nprint(title)\n");
    assert_eq!(renamed("## See [f] and [f.x].\nlet a = 1\nfn §f() -> num => a\n".into(), "g"), Ok("## See [g] and [g.x].\nlet a = 1\nfn g() -> num => a\n".into()));
}

#[test]
fn rename_reaches_the_files_that_import() {
    let other = "use \"./main\" as m\n\n# m.one stays\nlet t: m.T = {a: m.one()}\nprint(\"m.one ${m.one()}\", t.a)\n";
    let main = "fn §one() -> num => 1\ntype T = {a: num}\n";
    let saved = main.replace('§', "");
    let mut e = Editor::new(&[("main.mt", &saved), ("other.mt", other), ("apart.mt", "fn one() -> num => 1\n")]);
    let mut files = e.rename(main, "first").unwrap();
    files.sort();
    let edited = other.replace("a: m.one", "a: m.first").replace("${m.one", "${m.first");
    assert_eq!(files, [("main.mt".into(), main.replace("§one", "first")), ("other.mt".into(), edited)]);
}

#[test]
fn a_rename_that_would_break_something_is_refused() {
    let mut e = Editor::new(&[]);
    let mut refused = |text: &str, new: &str, why: &str| {
        let message = e.rename(text, new).unwrap_err();
        assert!(message.contains(why), "{message}");
    };
    refused("let §a = 1\n", "let", "'let' cannot be a name");
    refused("let §a = 1\n", "2b", "cannot be a name");
    refused("let §a = 1\n", "", "cannot be a name");
    refused("let §a = 1\n", "len", "'len' is built in");
    refused("let b = 1\nfn f(§a: num) -> num => a + b\n", "b", "already means something else");
    refused("let r = {a: 1}\nr.§a\n", "b", "follows a dot");
    refused("let r = {§a: 1}\n", "b", "not a name that a rename can follow");
    refused("let a = 1 §\n", "b", "no name here");
    refused("let §a = 1\nlet =\n", "b", "line 2 has to parse first");
    refused(&shop("fn find", "find(id: num) -> User? =>"), "get", "would break the program");
}

#[test]
fn disconnected_evidence_is_a_warning() {
    let mut e = Editor::new(&[]);
    let uri = e.uri("main.mt");
    e.open("main.mt", "let x = gauss(0, 1)\ngiven(x, gauss(0, 1) > 0)\n");
    let found = e.diagnostics(&uri);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["severity"], 2);
    assert_eq!(found[0]["range"]["start"]["line"], 1);
    e.open("main.mt", "let x = gauss(0, 1)\ngiven(x, x > 0)\n");
    assert!(e.diagnostics(&uri).is_empty());
}
