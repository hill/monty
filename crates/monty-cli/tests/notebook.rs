//! `monty notebook`, `monty kernel` and `monty export`, as the browser, an
//! editor and a reader meet them.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

/// A folder with one notebook in it, which is also home.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, source: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("monty-nb-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.mt"), source).unwrap();
        let chart = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/chart.ppm");
        std::fs::copy(chart, dir.join("chart.ppm")).unwrap();
        Folder(dir)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn write(&self, text: &str) {
        std::fs::write(self.0.join("a.mt"), text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_monty"));
        c.args(args).current_dir(&self.0).env("HOME", &self.0).env_remove("MONTY_PATH");
        c.env("MONTY_FAKE", "1").env("XDG_CACHE_HOME", self.0.join("cache"));
        c
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Site {
    child: Child,
    host: String,
    token: String,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Reply {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

impl Site {
    fn open(folder: &Folder) -> Site {
        let mut child =
            folder.command(&["notebook", "--no-browser", "a.mt"]).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let (host, token) = line.trim().split_once("http://").unwrap().1.split_once("/?token=").unwrap();
        Site { child, host: host.into(), token: token.into() }
    }

    fn raw(&self, request: &str) -> Reply {
        let mut stream = TcpStream::connect(&self.host).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        let cut = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&all[..cut]).to_lowercase();
        let mut body = all[cut + 4..].to_vec();
        if head.contains("transfer-encoding: chunked") {
            body = unchunked(&body);
        }
        Reply { status: head[9..12].parse().unwrap(), head, body }
    }

    fn get(&self, path: &str, extra: &str) -> Reply {
        self.raw(&format!("GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nX-Monty-Token: {}\r\n{extra}\r\n", self.host, self.token))
    }

    fn post(&self, path: &str, body: Value) -> Reply {
        let body = body.to_string();
        self.raw(&format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nX-Monty-Token: {}\r\nContent-Length: {}\r\n\r\n{body}",
            self.host,
            self.token,
            body.len()
        ))
    }

    fn notebook(&self) -> Value {
        self.get("/api/notebook", "").json()
    }

    /// The events of a run, a line each.
    fn run(&self, cells: Value) -> Vec<Value> {
        let revision = self.notebook()["revision"].clone();
        lines(&self.post("/api/run", json!({"cells": cells, "sources": {}, "revision": revision})))
    }
}

fn lines(reply: &Reply) -> Vec<Value> {
    reply.text().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn unchunked(mut from: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let end = from.iter().position(|b| *b == b'\r').unwrap();
        let size = usize::from_str_radix(std::str::from_utf8(&from[..end]).unwrap(), 16).unwrap();
        if size == 0 {
            return out;
        }
        out.extend(&from[end + 2..end + 2 + size]);
        from = &from[end + 4 + size..];
    }
}

fn statuses(notebook: &Value) -> Vec<&str> {
    notebook["cells"].as_array().unwrap().iter().map(|c| c["status"].as_str().unwrap()).collect()
}

const THREE: &str = "# %% x\nlet x = 1\n\n# %%\nlet y = x + 1\ny\n\n# %% [markdown]\n# # Title\n#\n# About $x$.\n";

#[test]
fn only_the_page_it_opened_may_talk_to_it() {
    let folder = Folder::new("strangers", THREE);
    let site = Site::open(&folder);
    assert!(site.host.starts_with("127.0.0.1:"));
    let ask = |head: &str| site.raw(&format!("GET /api/notebook HTTP/1.1\r\nConnection: close\r\n{head}\r\n")).status;
    let (host, token) = (format!("Host: {}\r\n", site.host), format!("X-Monty-Token: {}\r\n", site.token));
    assert_eq!(ask(&(host.clone() + &token)), 200);
    assert_eq!(ask(&host), 403);
    assert_eq!(ask(&(host.clone() + "X-Monty-Token: x\r\n")), 403);
    assert_eq!(ask(&format!("Host: evil.example\r\n{token}")), 403);
    assert_eq!(ask(&format!("Host: evil.example:{}\r\n{token}", site.host.split(':').nth(1).unwrap())), 403);
    assert_eq!(ask(&format!("{host}{token}Origin: http://evil.example\r\n")), 403);
    assert_eq!(ask(&format!("{host}{token}Origin: http://{}\r\n", site.host)), 200);
    assert_eq!(site.get("/artifact/../a.mt", "").status, 404);
    assert_eq!(site.get("/artifact/%2e%2e%2fa.mt", "").status, 404);
    assert_eq!(site.post("/api/nothing", json!({})).status, 404);
}

#[test]
fn the_page_fetches_nothing_from_elsewhere() {
    let folder = Folder::new("page", THREE);
    let site = Site::open(&folder);
    let page = site.get("/", "");
    assert!(page.head.contains("default-src 'none'") && page.head.contains("no-referrer"));
    let nonce = page.head.split("'nonce-").nth(1).unwrap().split('\'').next().unwrap().to_string();
    let text = page.text();
    assert!(text.to_lowercase().contains(&format!("<script nonce=\"{nonce}\">")));
    assert!(!text.contains("{{"), "every slot is filled");
    for outside in ["src=\"http", "href=\"http", "@import", "onclick=", "url(http"] {
        assert!(!text.contains(outside), "{outside}");
    }
}

#[test]
fn a_run_reports_each_cell_as_it_settles() {
    let folder = Folder::new("run", THREE);
    let site = Site::open(&folder);
    let events = site.run(json!([1]));
    assert_eq!(events[0], json!({"plan": [0, 1]}));
    assert_eq!((&events[1]["cell"]["index"], &events[2]["cell"]["index"]), (&json!(0), &json!(1)));
    assert!(events[2]["cell"]["html"].as_str().unwrap().contains("<pre>2</pre>"));
    let end = &events[3]["notebook"];
    assert_eq!(statuses(end), ["ready", "ready", "ready"]);
    assert_eq!(end["cells"][2]["headings"], json!([[1, "Title"]]));
    assert_eq!(folder.read("a.mt"), THREE, "running is not saving");
}

#[test]
fn a_save_never_writes_over_somebody_elses_edit() {
    let folder = Folder::new("save", THREE);
    let site = Site::open(&folder);
    let first = site.notebook();
    let edit = |revision: &Value, text: &str| site.post("/api/save", json!({"sources": {"0": text}, "revision": revision}));
    let saved = edit(&first["revision"], "let x = 7");
    assert_eq!(saved.status, 200);
    let ours = folder.read("a.mt");
    assert_eq!(ours, THREE.replace("x = 1", "x = 7"));
    let stale = edit(&first["revision"], "let x = 8");
    assert_eq!((stale.status, folder.read("a.mt")), (409, ours.clone()));

    let theirs = ours.replace("Title", "Theirs");
    folder.write(&theirs);
    assert_eq!(site.get("/api/disk", "").json(), json!({"changed": true}));
    let lost = edit(&saved.json()["revision"], "let x = 9");
    assert!(lost.status == 409 && lost.text().contains("changed on disk"), "{}", lost.text());
    assert_eq!(folder.read("a.mt"), theirs);
    assert_eq!(site.post("/api/reload", json!({})).json()["cells"][2]["headings"], json!([[1, "Theirs"]]));

    folder.write(&format!("<<<<<<< ours\n{theirs}=======\n{theirs}>>>>>>> theirs\n"));
    let conflicted = site.post("/api/reload", json!({})).json();
    let refused = edit(&conflicted["revision"], "let x = 9");
    assert!(refused.status == 409 && refused.text().contains("Git conflict"), "{}", refused.text());
    let run = site.run(Value::Null);
    assert!(run.last().unwrap()["error"].as_str().unwrap().contains("Git conflict"));
}

#[test]
fn cells_are_added_renamed_turned_and_removed() {
    let folder = Folder::new("structure", "# %% a\nlet x = 1\n# %% b\nx\n");
    let site = Site::open(&folder);
    let change = |operation: Value| {
        let revision = site.notebook()["revision"].clone();
        site.post("/api/structure", json!({"sources": {}, "revision": revision, "operation": operation}))
    };
    assert_eq!(change(json!({"op": "insert", "after": 0, "kind": "code"})).json()["inserted"], 1);
    change(json!({"op": "rename", "index": 0, "name": "first"}));
    change(json!({"op": "kind", "index": 2, "kind": "markdown"}));
    let bad = change(json!({"op": "rename", "index": 0, "name": "no good"}));
    assert_eq!(bad.status, 409);
    let text = folder.read("a.mt");
    assert!(text.starts_with("# %% first\nlet x = 1\n") && text.contains("# %% [markdown] b\n# x"), "{text}");
    change(json!({"op": "delete", "index": 0}));
    assert!(!folder.read("a.mt").contains("let x"));
    assert_eq!(change(json!({"op": "delete", "index": 9})).status, 409);
}

#[test]
fn a_picture_is_sent_whole_or_in_part() {
    let folder = Folder::new("picture", "# %%\nimage(\"chart.ppm\")\n");
    let site = Site::open(&folder);
    let events = site.run(Value::Null);
    let cell = &events[1]["cell"];
    let html = cell["html"].as_str().unwrap();
    assert!(html.contains("<img src=\"/artifact/"), "{cell}");
    assert!(!html.contains("a.mt"));
    let url = html.split("src=\"").nth(1).unwrap().split('"').next().unwrap();
    let whole = site.get(url, "");
    assert!(whole.status == 200 && whole.head.contains("content-type: image/png") && whole.body.starts_with(b"\x89PNG"));
    let part = site.get(url, "Range: bytes=1-3\r\n");
    assert_eq!((part.status, part.body.as_slice()), (206, &b"PNG"[..]));
    assert!(part.head.contains(&format!("content-range: bytes 1-3/{}", whole.body.len())));
    assert_eq!(site.get(url, "Range: bytes=99999-\r\n").status, 416);
}

const SEEN: &str = "# %% found\nlet img = image(\"chart.ppm\")\nimg.find(\"step\")\n# %% ranked\nlayer Mine: Model {\n  \
    fn detect(picture, query) => {found: [{x: 1, y: 2, width: 3, height: 2, score: 0.4}]}\n}\n\
    provide Mine { img.find(\"step\") }\n# %% said\naudio(\"call.m4a\").text()\n";

fn with_call(name: &str) -> Folder {
    let folder = Folder::new(name, SEEN);
    let call = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/call.m4a");
    std::fs::copy(call, folder.0.join("call.m4a")).unwrap();
    folder
}

#[test]
fn what_a_model_found_says_how_sure_it_is_and_who_says_so() {
    let folder = with_call("media");
    let (mut editor, _) = Editor::open(&folder);
    let heard = editor.ask(1, "run", json!({"cells": [0, 1, 2]}));
    let data = |n: usize| heard[n]["cell"]["outputs"][0]["data"].clone();
    let found = &data(1)["application/vnd.monty.image+json"]["regions"][0];
    assert_eq!((&found["label"], &found["confidence"], &found["score"], &found["via"]), (&json!("step"), &json!(0.9), &Value::Null, &json!("fake")));
    let asked = &heard[1]["cell"]["operations"][0];
    assert_eq!((&asked["operation"], &asked["status"], &asked["provider"]), (&json!("detect"), &json!("computed"), &json!("fake-1")));
    let ranked = &data(2)["application/vnd.monty.image+json"]["regions"][0];
    assert_eq!((&ranked["confidence"], &ranked["score"], &ranked["box"]), (&Value::Null, &json!(0.4), &json!([1.0, 2.0, 4.0, 4.0])));
    let said = data(3);
    let player = said.as_object().unwrap().iter().find(|(k, _)| k.contains("transcript")).unwrap().1;
    assert_eq!(player["words"][1]["label"].as_str().or(player["words"][1]["word"].as_str()), Some("world"), "{player}");
    assert_eq!(player["text"], "hello world the budget is fine");

    let done = folder.command(&["export", "a.mt"]).output().unwrap();
    assert!(done.status.success(), "{done:?}");
    let page = folder.read("a.html");
    for held in ["step 90%", "step score 0.40", "detect by fake-1, cached", "data:audio/mp4;base64,", "<p class=\"words\">hello world", "transcribe by fake-1"] {
        assert!(page.contains(held), "{held}");
    }
}

#[test]
fn a_run_stops_and_the_session_stays() {
    let folder = Folder::new("stop", "# %%\nlet x = 41\n# %%\nwhile true {}\n# %%\nx + 1\n");
    let site = Site::open(&folder);
    site.run(json!([0]));
    let events = std::thread::scope(|s| {
        let run = s.spawn(|| site.run(json!([1, 2])));
        while statuses(&site.notebook())[1] != "running" {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(site.post("/api/stop", json!({})).status, 200);
        run.join().unwrap()
    });
    let end = &events.last().unwrap()["notebook"];
    assert_eq!(end["cells"][1]["error"], "interrupted");
    assert_eq!(statuses(end), ["ready", "error", "stale"]);
    assert_eq!(site.run(json!([2]))[0], json!({"plan": [2]}), "the first cell's value was kept");
}

/// An editor at the other end of a kernel's pipes.
struct Editor {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Editor {
    fn open(folder: &Folder) -> (Editor, Value) {
        let mut child = folder
            .command(&["kernel", "a.mt"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (to, from) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut editor = Editor { child, to, from };
        let ready = editor.hear();
        (editor, ready)
    }

    fn say(&mut self, id: u32, method: &str, params: Value) {
        writeln!(self.to, "{}", json!({"id": id, "method": method, "params": params})).unwrap();
    }

    fn hear(&mut self) -> Value {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    /// What it says up to the answer.
    fn ask(&mut self, id: u32, method: &str, params: Value) -> Vec<Value> {
        self.say(id, method, params);
        let mut out = vec![self.hear()];
        while out.last().unwrap().get("event").is_some() {
            out.push(self.hear());
        }
        out
    }
}

#[test]
fn an_editor_runs_its_own_text() {
    let folder = Folder::new("kernel", THREE);
    let (mut editor, ready) = Editor::open(&folder);
    assert_eq!(ready["event"], "ready");
    assert!(ready["artifacts"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    let source = "# %%\nuse \"stats\"\nlet d = gauss(0, 1)\nd\n# %%\nprint(\"{\\\"event\\\": 1}\")\nTable({a: [1, 2]})\n# %%\nlet k = slider(0, 5, value: 1)\nk\n# %%\nk * 10\n";
    let heard = editor.ask(1, "run", json!({"cells": [0, 1, 2, 3], "source": source}));
    assert_eq!(heard[0], json!({"id": 1, "event": "plan", "cells": [0, 1, 2, 3]}));
    let data = |cell: &Value, n: usize| cell["outputs"][n]["data"].clone();
    let dist = &data(&heard[1]["cell"], 0)["application/vnd.monty.distribution+json"];
    assert_eq!((&dist["domain"], &dist["sample_count"]), (&json!("continuous"), &json!(2000)));
    assert_eq!(dist["summary"]["quantiles"].as_object().unwrap().len(), 5);
    let printed = &heard[2]["cell"]["outputs"][0];
    assert_eq!((&printed["data"]["text/plain"], &printed["metadata"]["stream"]), (&json!("{\"event\": 1}"), &json!("stdout")));
    let table = &data(&heard[2]["cell"], 1)["application/vnd.monty.table+json"];
    assert_eq!((&table["columns"], &table["rows"]), (&json!([{"name": "a", "numeric": true}]), &json!([["1"], ["2"]])));
    let input = &data(&heard[3]["cell"], 0)["application/vnd.monty.input+json"];
    assert_eq!((&input["kind"], &input["binding"], &input["value"]), (&json!("slider"), &json!("k"), &json!(1.0)));
    assert_eq!(heard[5]["result"]["ran"], json!([0, 1, 2, 3]));

    let moved = editor.ask(2, "input", json!({"binding": "k", "value": 4, "source": source}));
    assert_eq!(data(&moved[2]["cell"], 0)["text/plain"], "40");
    assert_eq!(moved[3]["result"]["ran"], json!([2, 3]));
    let wrong = editor.ask(3, "input", json!({"binding": "z", "value": 4}));
    assert_eq!(wrong[0], json!({"id": 3, "error": "unknown input 'z'; run its cell first"}));
    assert_eq!(editor.ask(4, "dance", json!({}))[0]["error"], "unknown method 'dance'");
    assert_eq!(editor.ask(5, "run", json!({"cells": [77]}))[0]["error"], "unknown cell");
    writeln!(editor.to, "not json").unwrap();
    assert!(editor.hear()["error"].as_str().unwrap().starts_with("malformed request"));
    assert_eq!(editor.ask(6, "shutdown", json!({}))[0], json!({"id": 6, "result": {}}));
    assert!(editor.child.wait().unwrap().success());
    assert_eq!(folder.read("a.mt"), THREE);
}

#[test]
fn an_editor_stops_a_cell_and_keeps_the_rest() {
    let folder = Folder::new("interrupt", "# %%\nlet x = 41\n# %%\nwhile true {}\n# %%\nx + 1\n");
    let (mut editor, _) = Editor::open(&folder);
    editor.ask(1, "run", json!({"cells": [0]}));
    editor.say(2, "run", json!({"cells": [1]}));
    assert_eq!(editor.hear()["event"], "plan");
    std::thread::sleep(Duration::from_millis(200));
    editor.say(3, "interrupt", json!({}));
    let mut heard = vec![editor.hear(), editor.hear(), editor.hear()];
    heard.sort_by_key(|h| h["id"].as_u64());
    assert_eq!(heard[2], json!({"id": 3, "result": {}}));
    let stopped = heard.iter().find(|h| h["event"] == "cell").unwrap();
    assert_eq!((&stopped["cell"]["status"], &stopped["cell"]["error"]), (&json!("error"), &json!("interrupted")));
    let after = editor.ask(4, "run", json!({"cells": [2]}));
    assert_eq!(after.last().unwrap()["result"]["ran"], json!([2]));
    // A signal is how some editors ask.
    // Safety: the child is ours and has not been waited for.
    unsafe { libc::kill(editor.child.id() as i32, libc::SIGINT) };
    assert!(editor.ask(5, "run", json!({"cells": [2]})).last().unwrap().get("result").is_some());
    drop(editor.to);
    assert!(editor.child.wait().unwrap().success(), "a closed editor ends its kernel");
}

#[test]
fn an_export_reads_with_scripts_off() {
    let source = "# %% [markdown]\n# # Counts & sums\n# %% t\nTable({a: [1, 2], b: [\"<x>\", \"y\"]})\n# %%\nimage(\"chart.ppm\")\n# %%\nuse \"plot\"\nplot.line([1, 2, 3], [3, 1, 2])\n# %%\ngauss(0, 1)\n";
    let folder = Folder::new("export", source);
    let done = folder.command(&["export", "a.mt"]).output().unwrap();
    assert_eq!((done.status.code(), String::from_utf8_lossy(&done.stdout).trim()), (Some(0), "a.html"), "{done:?}");
    let page = folder.read("a.html");
    for held in ["<title>Counts &amp; sums</title>", "<td>&lt;x&gt;</td>", "src=\"data:image/png;base64,", "class=\"chart\"><svg", "class=\"view density\""] {
        assert!(page.contains(held), "{held}");
    }
    for absent in ["<script", "<button", "data-seek", "src=\"http", "href=\"http", "<textarea", "token"] {
        assert!(!page.contains(absent), "{absent}");
    }
    let named = folder.command(&["export", "-o", "b.html", "a.mt"]).output().unwrap();
    assert!(named.status.success());
    assert_eq!(folder.read("b.html").len() / 1000, page.len() / 1000);
}

#[test]
fn an_export_refuses_a_notebook_that_fails() {
    let folder = Folder::new("refuse", "# %% bad\nlet xs = [1]\nxs[3]\n");
    let failed = folder.command(&["export", "a.mt"]).output().unwrap();
    let said = String::from_utf8_lossy(&failed.stderr).to_string();
    assert_eq!(failed.status.code(), Some(1));
    assert!(said.contains("cannot export: cell 'bad'") && said.contains("line 2"), "{said}");
    assert!(!folder.0.join("a.html").exists());
    let over = folder.command(&["export", "-o", "a.mt", "a.mt"]).output().unwrap();
    assert!(!over.status.success() && folder.read("a.mt").starts_with("# %% bad"));
    let gone = folder.command(&["export", "nope.mt"]).output().unwrap();
    assert!(String::from_utf8_lossy(&gone.stderr).contains("cannot read 'nope.mt'"));
}
