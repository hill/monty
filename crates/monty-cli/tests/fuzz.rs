//! Odd input to the packages that ship, through the binary a person runs. A
//! program may fail, and has to say so in its own words. It may not panic,
//! crash or hang.
//!
//! The seeds are fixed. `MONTY_FUZZ=20 cargo test -p monty-cli --test fuzz`
//! runs 20 times as much, and `MONTY_FUZZ_SEED` starts somewhere else.
//!
//! Every file is written in a folder under the temp directory. No text made up
//! here holds a slash, so none of it is a path out of there or an address. The
//! network is this machine's loopback and nothing else.

use monty_syntax::ast::{Lit, Signature, StmtKind, TypeExpr};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one program may take. Each does a few seconds' work at most.
const PATIENCE: Duration = Duration::from_secs(60);

fn setting(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

struct Dice(u64);

impl Dice {
    fn new(salt: u64) -> Dice {
        Dice(setting("MONTY_FUZZ_SEED", 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt)
    }

    /// Splitmix64.
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % sides as u64) as usize
    }

    fn of<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.roll(from.len())]
    }

    /// The same bytes with a few of them changed, dropped, doubled or cut off.
    fn damage(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        for _ in 0..1 + self.roll(6) {
            if out.is_empty() {
                break;
            }
            let at = self.roll(out.len());
            match self.roll(6) {
                0 => out[at] = self.roll(256) as u8,
                1 => out[at] = b"\0\r\n\",;: \xff0-9"[self.roll(12)],
                2 => {
                    out.remove(at);
                }
                3 => {
                    let end = (at + 1 + self.roll(20)).min(out.len());
                    let piece = out[at..end].to_vec();
                    out.splice(at..at, piece);
                }
                4 => out[at] ^= 1 << self.roll(8),
                _ => {
                    if self.roll(3) == 0 {
                        out.truncate(at);
                    }
                }
            }
        }
        out
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("monty-fuzz-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn monty(dir: &Path, args: &[&str]) -> Child {
    let mut c = Command::new(env!("CARGO_BIN_EXE_monty"));
    c.args(args).current_dir(dir).env("HOME", dir).env("MONTY_DEBUG", "1").env_remove("MONTY_PATH");
    let log = std::fs::File::create(dir.join("said")).unwrap();
    c.stdin(Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap()
}

/// Waits for a program, and gives back all it printed.
#[track_caller]
fn ended(dir: &Path, mut child: Child, source: &str) -> String {
    let deadline = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let said = String::from_utf8_lossy(&std::fs::read(dir.join("said")).unwrap()).into_owned();
    let fine = status.is_some_and(|s| matches!(s.code(), Some(0 | 1))) && !broke(&said);
    assert!(fine, "{status:?}\n{source}\n{said}");
    said
}

fn broke(said: &str) -> bool {
    said.contains("panicked at") || said.contains("monty itself failed")
}

/// Runs each piece as a test of its own, since one that fails ends there and
/// the next goes on.
#[track_caller]
fn run(dir: &Path, uses: &str, pieces: &[String]) {
    let mut source = uses.to_string();
    for (i, piece) in pieces.iter().enumerate() {
        source += &format!("\ntest \"{i}\" {{\n{piece}\n}}\n");
    }
    std::fs::write(dir.join("odd.mt"), &source).unwrap();
    let said = ended(dir, monty(dir, &["test", "odd.mt"]), &source);
    // A program that does not check runs nothing, and would prove nothing.
    let ran: usize = said.lines().last().unwrap_or_default().split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<usize>().ok()).sum();
    assert_eq!(ran, pieces.len(), "{source}\n{}", said.lines().take(20).collect::<Vec<_>>().join("\n"));
}

// ── calls made up from a package's own declarations ────────────────────

struct Package {
    name: &'static str,
    fns: Vec<Signature>,
    types: HashMap<String, TypeExpr>,
    /// How long most lists in a call are, since a chart wants its columns alike.
    long: Cell<usize>,
}

const WORDS: [&str; 26] = [
    "", "a", "b", "t", "x y", "0", "-1", "1e999", "é漢🙂", "\\n", "\\t", "\\r\\n", "\\\"", "'", "%", "%zz", "%ff", "<b>", "&amp;",
    "{}", "[1", ";", ",", "--a", "select", "a:b",
];

const SQL: [&str; 24] = [
    "select 1", "select * from t", "select ?", "select :a", "select $a, @b", "insert into t values (?, ?)", "create table t(a, b)",
    "create table if not exists u(a integer primary key, b text not null)", "drop table t", "begin", "commit", "rollback",
    "with recursive c(n) as (select 1 union all select n + 1 from c where n < 50) select n from c", "select zeroblob(20)",
    "select 1;select 2", "select x'ff00'", "select 9223372036854775807", "select 1e999", "pragma table_info(t)", "select a from",
    "values (1),(2)", "select randomblob(-1)", "explain select 1", "",
];

impl Package {
    fn read(name: &'static str, without: &[&str]) -> Package {
        let source = match name {
            "http" => monty_std::http::PACKAGE.source,
            "sqlite" => monty_std::sqlite::PACKAGE.source,
            "web" => monty_std::web::PACKAGE.source,
            "plot" => monty_std::plot::PACKAGE.source,
            "sys" => monty_std::sys::PACKAGE.source,
            _ => monty_std::csv::PACKAGE.source,
        };
        let mut package = Package { name, fns: vec![], types: HashMap::new(), long: Cell::new(0) };
        for stmt in monty_syntax::parse(source).unwrap() {
            match stmt.kind {
                StmtKind::NativeFn(sig) => package.fns.push(*sig),
                StmtKind::Fn(f) => package.fns.push(f.sig),
                StmtKind::Type { name, ty, .. } => {
                    package.types.insert(name, ty);
                }
                _ => {}
            }
        }
        package.fns.retain(|f| !f.name.starts_with('_') && !without.contains(&f.name.as_str()));
        package
    }

    fn word(&self, d: &mut Dice) -> String {
        let mut out = String::new();
        for _ in 0..d.roll(4) {
            out += d.of(&WORDS);
        }
        if d.roll(60) == 0 { out.repeat(5000) } else { out }
    }

    /// A value whose type is nobody's business, for a type parameter.
    fn anything(&self, d: &mut Dice) -> String {
        match d.roll(9) {
            0 => self.number(d),
            1 => format!("\"{}\"", self.word(d)),
            2 => "true".into(),
            3 => format!("[{}, {}]", self.number(d), self.number(d)),
            4 => format!("{{a: {}, b: \"{}\"}}", self.number(d), self.word(d)),
            5 => format!("[{{a: {}, b: [\"{}\"]}}]", self.number(d), self.word(d)),
            6 => format!("json_text(\"{{\\\"a\\\": [1, null, {{\\\"b\\\": {}}}]}}\")", d.roll(9)),
            7 => "{}".into(),
            _ => format!("[[{}], [{}]]", self.number(d), self.number(d)),
        }
    }

    fn number(&self, d: &mut Dice) -> String {
        const NUMBERS: [&str; 20] = [
            "0", "1", "2", "3", "7", "-1", "0.5", "-0.25", "200", "404", "1e-320", "1e9", "2147483648", "9007199254740993", "1e18",
            "1e300", "-1e300", "(1e308 * 10)", "(-1e308 * 10)", "(1e308 * 10 - 1e308 * 10)",
        ];
        if d.roll(4) > 0 { format!("{}", d.roll(2000) as f64 / 8.0) } else { d.of(&NUMBERS).into() }
    }

    fn value(&self, d: &mut Dice, t: &TypeExpr, vars: &mut HashMap<String, String>, depth: usize) -> String {
        match t {
            TypeExpr::Refined(base, _) => match &**base {
                TypeExpr::Named(n, _) if n == "str" => format!("\"{}\"", d.of(&["select 1", "create table t(a)", "nonsense"])),
                _ => d.of(&["1", "2", "3"]).into(),
            },
            TypeExpr::Opt(_) if d.roll(3) == 0 => "missing".into(),
            TypeExpr::Opt(x) => self.value(d, x, vars, depth),
            TypeExpr::List(x) => {
                let long = if d.roll(12) == 0 { d.roll(5) } else { self.long.get() };
                let items: Vec<_> = (0..long).map(|_| self.value(d, x, vars, depth)).collect();
                format!("[{}]", items.join(", "))
            }
            TypeExpr::Record(fields) => {
                let fields: Vec<_> = fields.iter().map(|f| format!("{}: {}", f.name, self.value(d, &f.ty, vars, depth))).collect();
                format!("{{{}}}", fields.join(", "))
            }
            TypeExpr::Fn(takes, gives) => {
                let takes: Vec<_> = takes.iter().enumerate().map(|(i, t)| format!("p{i}: {}", self.written(t))).collect();
                format!("fn({}) => {}", takes.join(", "), self.value(d, gives, vars, depth + 1))
            }
            TypeExpr::App(_, inner, _) => format!("{}.stream()", self.value(d, &TypeExpr::List(Box::new(inner[0].clone())), vars, depth)),
            TypeExpr::Union(all) => match &all[d.roll(all.len())] {
                Lit::Str(s) => format!("\"{s}\""),
                other => panic!("{other:?}"),
            },
            TypeExpr::Named(name, _) => match name.as_str() {
                "num" => self.number(d),
                "bool" => d.of(&["true", "false"]).into(),
                "str" if self.name == "sqlite" && d.roll(3) > 0 => format!("\"{}\"", d.of(&SQL)),
                "str" => format!("\"{}\"", self.word(d)),
                "dur" => d.of(&["0s", "1s", "90s", "(0s - 1s)"]).into(),
                "Json" => format!("json_of({})", self.anything(d)),
                _ if vars.contains_key(name) => vars[name].clone(),
                _ => match self.types.get(name) {
                    Some(t) => self.value(d, t, vars, depth),
                    None => self.made(d, name, depth),
                },
            },
            other => panic!("no value is made up for {other:?}"),
        }
    }

    fn written(&self, t: &TypeExpr) -> String {
        match t {
            TypeExpr::Named(n, _) if self.types.contains_key(n) => format!("{}.{n}", self.name),
            TypeExpr::Named(n, _) => n.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// A value of a native type, from a function that gives one back.
    fn made(&self, d: &mut Dice, name: &str, depth: usize) -> String {
        match name {
            "Source" => return "missing".into(),
            "Db" if d.roll(4) > 0 => return "sqlite.memory()".into(),
            _ => {}
        }
        let gives = |f: &&Signature| matches!(&f.ret, Some(TypeExpr::Named(n, _)) if n == name);
        let mut from: Vec<&Signature> = self.fns.iter().filter(gives).collect();
        if depth > 1 {
            from.sort_by_key(|f| f.params.iter().filter(|p| p.default.is_none()).count());
            from.truncate(1);
        }
        assert!(!from.is_empty(), "nothing in {} gives a {name}", self.name);
        let f = from[d.roll(from.len())];
        self.call(d, f, depth + 1)
    }

    fn call(&self, d: &mut Dice, f: &Signature, depth: usize) -> String {
        let mut vars: HashMap<String, String> = f.tyvars.names.iter().map(|v| (v.clone(), self.anything(d))).collect();
        let mut args = vec![];
        for p in &f.params {
            if p.default.is_some() && d.roll(2) == 0 {
                continue;
            }
            // Room for what a column of numbers and its labels need.
            let value = match (self.name, f.name.as_str(), p.name.as_str()) {
                ("sqlite", _, "params") => d.of(&["[]", "[1]", "(1, \"x\")", "{a: 1}", "{a: 1, b: \"x\"}", "[missing]", "{a: [1]}"]).into(),
                ("sqlite", "insert", "row") => d.of(&["{a: 1, b: 2}", "{a: \"x\"}", "{c: 1}", "{a: missing, b: [1]}"]).into(),
                ("sqlite", "insert_all", "batch") => d.of(&["[{a: 1, b: 2}]", "[{c: 1}]"]).into(),
                ("csv", "write" | "format", "rows") => {
                    d.of(&["[{a: 1, b: \"x,\\\"\"}]", "[{a: missing}]", "[{a: [1], b: {c: 2}}]", "[{}]"]).into()
                }
                ("csv", _, "kinds") => d.of(&["{a: \"num\"}", "{a: \"num?\", b: \"json\"}", "{z: \"str\"}", "{a: \"what\"}", "{}"]).into(),
                ("plot", "heatmap", "rows") => d.of(&["[[1, 2], [3, 4]]", "[[1], [2, 3]]", "[[0, 0]]", "[[1e300, -1e300]]"]).into(),
                ("plot", "box", "groups") => d.of(&["{a: [1, 2, 3], b: [4]}", "{a: [1, 1]}", "{}", "[1, 2, 3]"]).into(),
                ("http", "input", "kinds") => d.of(&["{a: \"num\"}", "{a: \"num?\"}", "{a: \"what\"}", "{}"]).into(),
                ("http", "header", "message") => {
                    let kind = TypeExpr::Named(d.of(&["Request", "Response"]).into(), p.pos);
                    self.value(d, &kind, &mut vars, depth)
                }
                ("http", "el", "attributes") => d.of(&["{}", "{class: \"a\"}", "{href: \"javascript:1\", hidden: true}", "{n: 1}"]).into(),
                ("http", "el", "children") => d.of(&["\"x<\"", "[]", "[\"a\", \"b\"]", "http.escape(\"<\")", "3"]).into(),
                _ => match p.ty.as_ref().unwrap() {
                    TypeExpr::Named(v, _) if f.tyvars.bounds.iter().any(|(n, bound)| n == v && bound == "nums") => {
                        let list = self.value(d, &TypeExpr::List(Box::new(TypeExpr::Named("num".into(), p.pos))), &mut vars, depth);
                        if d.roll(2) == 0 { format!("Column({list})") } else { list }
                    }
                    t => self.value(d, t, &mut vars, depth),
                },
            };
            args.push(format!("{}: {value}", p.name));
        }
        format!("{}.{}({})", self.name, f.name, args.join(", "))
    }
}

fn calls(name: &'static str, without: &[&str], rounds: u64) {
    let (dir, package) = (Folder::new(name), Package::read(name, without));
    let mut d = Dice::new(name.len() as u64);
    for _ in 0..rounds * setting("MONTY_FUZZ", 1) {
        let mut pieces = vec![];
        for f in &package.fns {
            for _ in 0..4 {
                package.long.set(d.roll(7));
                let call = package.call(&mut d, f, 0);
                pieces.push(match &f.ret {
                    Some(TypeExpr::Named(n, _)) if n == "nil" => format!("  {call}"),
                    Some(TypeExpr::Named(n, _)) if n == "Plot" => format!("  let made = {call}\n  print(len(made.svg()), len(made.text()))"),
                    Some(TypeExpr::App(..)) => format!("  print({call}.take(20).collect())"),
                    _ => format!("  print({call})"),
                });
            }
        }
        run(&dir.0, &format!("use \"{name}\""), &pieces);
    }
}

#[test]
fn odd_calls_to_plot() {
    calls("plot", &[], 60);
}

#[test]
fn odd_calls_to_sqlite() {
    calls("sqlite", &[], 60);
}

#[test]
fn odd_calls_to_csv() {
    calls("csv", &[], 60);
}

#[test]
fn odd_calls_to_sys() {
    // One ends the program and the other runs a command.
    calls("sys", &["exit", "sh"], 60);
}

#[test]
fn odd_calls_to_http_away_from_the_network() {
    let network = ["serve", "start", "run", "stop", "url", "send", "get", "post", "call", "fetch", "lines", "events", "download"];
    calls("http", &network, 40);
}

#[test]
fn odd_calls_to_web_away_from_the_network() {
    let network = ["request", "get", "post", "json", "markdown", "events", "ws", "ws_send", "ws_messages", "listen", "reply"];
    calls("web", &network, 200);
}

// ── damaged files ──────────────────────────────────────────────────────

#[test]
fn damaged_csv_files() {
    let dir = Folder::new("damaged-csv");
    let mut d = Dice::new(11);
    let whole: [&[u8]; 4] = [
        b"name,total,when\nAda,\"1,200\",90s\n\"Bo \"\"B\"\"\",3,\n",
        b"\xef\xbb\xbfa;b\r\n1;2\r\n\"x\r\ny\";4\r\n",
        b"a\tb\n1\t2\n\n3\t4",
        "naïve,漢字\n\"é\",🙂\n".as_bytes(),
    ];
    for _ in 0..40 * setting("MONTY_FUZZ", 1) {
        let mut pieces = vec![];
        for i in 0..80 {
            let made = d.damage(whole[i % whole.len()]);
            std::fs::write(dir.0.join(format!("{i}.csv")), made).unwrap();
            let separator = d.of(&["", "", ",", ";", "\\t", "\u{1F642}"]);
            pieces.push(match i % 4 {
                0 => format!("  print(csv.read(\"{i}.csv\", separator: \"{separator}\"))"),
                1 => format!("  print(csv.typed(\"{i}.csv\", {{total: \"num?\", a: \"json\", when: \"dur\"}}))"),
                2 => format!("  for r in csv.rows(\"{i}.csv\", separator: \"{separator}\", header: false) {{ print(r) }}"),
                _ => format!("  print(csv.typed(\"{i}.csv\", {{total: \"num\"}}) as {{name: str, total: num}}[])"),
            });
        }
        run(&dir.0, "use \"csv\"", &pieces);
    }
}

#[test]
fn damaged_databases() {
    let dir = Folder::new("damaged-db");
    let make = "use \"sqlite\"\ntest \"0\" {\n  let db = sqlite.open(\"whole.db\")\n  db.script(\"create table t(a integer primary key, b text); create index i on t(b)\")\n  db.insert_all(\"t\", range(300).map(fn(i) => {a: i, b: \"row \".repeat(i % 9)}))\n  db.close()\n}\n";
    std::fs::write(dir.0.join("make.mt"), make).unwrap();
    ended(&dir.0, monty(&dir.0, &["test", "make.mt"]), make);
    let whole = std::fs::read(dir.0.join("whole.db")).unwrap();
    let mut d = Dice::new(12);
    for _ in 0..20 * setting("MONTY_FUZZ", 1) {
        let mut pieces = vec![];
        for i in 0..50 {
            // The head of a file and of each page is where the damage tells.
            let mut made = whole.clone();
            let page = d.roll(whole.len() / 4096) * 4096;
            let head = d.damage(&whole[page..page + 100]);
            made.splice(page..page + 100, head);
            std::fs::write(dir.0.join(format!("{i}.db")), made).unwrap();
            pieces.push(format!(
                "  let db = sqlite.open(\"{i}.db\")\n  print(db.tables())\n  print(db.count(\"t\"))\n  print(db.all(\"select * from t where b > 'row' order by b\"))\n  db.insert(\"t\", {{b: \"x\"}})"
            ));
        }
        run(&dir.0, "use \"sqlite\"", &pieces);
    }
}

// ── the network, on loopback ───────────────────────────────────────────

/// Sends bytes to a server here, and reads what comes back for a moment.
fn send(port: u16, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
        let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
        let _ = s.write_all(bytes);
        let _ = s.shutdown(std::net::Shutdown::Write);
        let _ = s.read_to_end(&mut out);
    }
    out
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

const REQUESTS: [&[u8]; 5] = [
    b"GET /echo?a=1&b=%20 HTTP/1.1\r\nHost: localhost\r\nCookie: a=b; c=\"d\"\r\n\r\n",
    b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 9\r\n\r\n{\"a\":[1]}",
    b"POST /echo HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    b"GET /files/said HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1-3\r\nIf-None-Match: \"x\"\r\n\r\n",
    b"POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 7\r\n\r\na=1&b=2",
];

/// A server that a failed assertion does not leave running.
struct Served(Child);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sends damaged requests to a server, which has to answer a good one after.
fn pestered(name: &str, source: &str, salt: u64) {
    let (dir, port) = (Folder::new(name), free_port());
    let source = source.replace("PORT", &port.to_string());
    std::fs::write(dir.0.join("server.mt"), &source).unwrap();
    std::fs::write(dir.0.join("page.txt"), "some words").unwrap();
    let child = Served(monty(&dir.0, &["server.mt"]));
    let good = b"GET /echo HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    let deadline = Instant::now() + PATIENCE;
    while send(port, good).is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut d = Dice::new(salt);
    for _ in 0..150 * setting("MONTY_FUZZ", 1) {
        let whole = REQUESTS[d.roll(REQUESTS.len())];
        send(port, &d.damage(whole));
    }
    let last = String::from_utf8_lossy(&send(port, good)).into_owned();
    drop(child);
    let said = String::from_utf8_lossy(&std::fs::read(dir.0.join("said")).unwrap()).into_owned();
    assert!(last.starts_with("HTTP/1.1 200") && !broke(&said), "{last}\n{said}");
}

#[test]
fn damaged_requests_to_http() {
    let source = r#"use "http"
let echo = fn(r: http.Request) -> http.Response {
  print(http.cookie(r, "a"), http.form(r, "a"), http.query(r, "a"), http.cross_site(r))
  return http.text("${r.body} ${http.input(r, {a: "num?"})}")
}
http.serve(PORT, http.app([http.route("GET /echo", echo), http.route("POST /echo", echo), http.files("/files", ".")]))
"#;
    pestered("server-http", source, 13);
}

#[test]
fn damaged_requests_to_web() {
    pestered("server-web", "use \"web\"\nfor r in web.listen(PORT) {\n  web.reply(r, 200, body: r.body)\n}\n", 14);
}

const ANSWERS: [&[u8]; 7] = [
    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 9\r\n\r\n{\"a\":[1]}",
    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n1\r\n!\r\n0\r\n\r\n",
    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: a\nid: 1\ndata: x\ndata: y\n\n: note\n\ndata: z\n\n",
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnone",
    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html><h1>A &amp; b</h1><p>c<ul><li>d</ul>",
    b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: x\r\n\r\n\x81\x02hi\x88\x00",
    b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 4\r\n\r\n\x1f\x8b\x08\x00",
];

#[test]
fn damaged_answers_to_a_client() {
    let dir = Folder::new("client");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let over = Arc::new(AtomicBool::new(false));
    let done = over.clone();
    let server = std::thread::spawn(move || {
        let mut d = Dice::new(15);
        for stream in listener.incoming() {
            if done.load(Ordering::SeqCst) {
                return;
            }
            let Ok(mut s) = stream else { continue };
            let whole = ANSWERS[d.roll(ANSWERS.len())];
            let answer = if d.roll(5) == 0 { whole.to_vec() } else { d.damage(whole) };
            let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = s.read(&mut [0; 4096]);
            let _ = s.write_all(&answer);
        }
    });
    let at = format!("http://127.0.0.1:{port}/");
    let asks = [
        format!("  print(http.get(\"{at}\", timeout: 1s))"),
        format!("  print(http.fetch(\"{at}\", timeout: 1s))"),
        format!("  print(http.lines(\"{at}\", timeout: 1s, idle: 1s).take(9).collect())"),
        format!("  print(http.events(\"{at}\", idle: 1s).take(9).collect())"),
        format!("  print(http.download(\"{at}\", \"got\", timeout: 1s))"),
        format!("  print(web.get(\"{at}\", timeout: 1s))"),
        format!("  print(web.json(\"{at}\", timeout: 1s))"),
        format!("  print(web.markdown(\"{at}\", timeout: 1s))"),
        format!("  print(web.events(\"{at}\", timeout: 1s).take(9).collect())"),
        format!("  let s = web.ws(\"ws://127.0.0.1:{port}/\", timeout: 1s)\n  print(web.ws_messages(s).take(9).collect())"),
    ];
    for _ in 0..setting("MONTY_FUZZ", 1) {
        let pieces: Vec<String> = (0..200).map(|i| asks[i % asks.len()].clone()).collect();
        run(&dir.0, "use \"http\"\nuse \"web\"", &pieces);
    }
    over.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect(("127.0.0.1", port));
    server.join().unwrap();
}
