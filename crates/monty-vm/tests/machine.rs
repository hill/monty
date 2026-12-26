//! What a program can do that its output alone does not show.

use monty_vm::{Program, Value};
use std::time::Duration;

fn program() -> Program {
    Program::new(None, monty_std::PACKAGES)
}

fn shown(p: &mut Program, source: &str) -> String {
    match p.run(source) {
        Ok(Some(v)) => p.present(&v),
        Ok(None) => "nothing".into(),
        Err(stop) => stop.to_string(),
    }
}

fn run(source: &str) -> String {
    shown(&mut program(), source)
}

#[test]
fn a_session_keeps_its_names() {
    let mut p = program();
    assert_eq!(shown(&mut p, "let n = 2\nfn twice() -> num => n * 2"), "nothing");
    assert_eq!(shown(&mut p, "n = 5\ntwice()"), "10");
    assert_eq!(shown(&mut p, "fn twice() -> num => n * 20"), "nothing");
    assert_eq!(shown(&mut p, "twice()"), "100");
    assert!(shown(&mut p, "nope").starts_with("error (line 1, col 1)"));
    assert_eq!(shown(&mut p, "n"), "5");
    assert_eq!(p.names().iter().map(|n| n.to_string()).collect::<Vec<_>>(), ["n", "twice"]);
}

#[test]
fn an_entry_reaches_a_package_by_name() {
    let mut p = program();
    let v = p.enter("math.sqrt(9)").map_err(|stop| stop.to_string());
    assert!(matches!(v, Ok(Some(Value::Num(n))) if n == 3.0), "{:?}", v.err());
}

#[test]
fn a_closure_sees_later_writes_and_a_round_does_not_share_its_variable() {
    let source = "let fs: (fn() -> num)[] = []
for i in range(3) { fs.push(fn() => i) }
fn counter() -> fn() -> num {
  let n = 0
  return fn() -> num {
    n = n + 1
    return n
  }
}
let c = counter()
c()
[fs[0](), fs[1](), fs[2](), c(), c()]";
    assert_eq!(run(source), "[0, 1, 2, 2, 3]");
}

#[test]
fn a_generator_keeps_the_provider_it_started_under() {
    let source = "service Name { fn get() -> str }
layer Ada: Name { fn get() -> str => \"Ada\" }
layer Bo: Name { fn get() -> str => \"Bo\" }
fn names() -> Stream[str] {
  yield Name.get()
  yield Name.get()
}
let out: str[] = []
provide Ada {
  for n in names() {
    provide Bo { out.push(n + Name.get()) }
  }
}
out";
    assert_eq!(run(source), r#"["AdaBo", "AdaBo"]"#);
}

#[test]
fn a_layer_that_calls_its_own_service_reaches_the_outer_one() {
    let source = "service Name { fn get() -> str }
layer Ada: Name { fn get() -> str => \"Ada\" }
layer Loud: Name { fn get() -> str => Name.get() + \"!\" }
provide Ada {
  provide Loud {
    provide Loud { print(Name.get()) }
  }
  print(Name.get())
}";
    let mut p = program();
    assert_eq!(p.captured(|p| shown(p, source)).1, "Ada!!\nAda\n");
}

#[test]
fn files_in_memory_answer_for_the_disk() {
    let source = "provide MemFs({\"a.txt\": \"one\", \"b.txt\": \"two\"}) {
  Fs.write(\"c.csv\", \"x\")
  print(read(\"a.txt\"), files(\"*.txt\"), Fs.exists(\"c.csv\"), Fs.exists(\"d\"))
  assert fails { read(\"d\") }
}";
    let mut p = program();
    assert_eq!(p.captured(|p| shown(p, source)).1, "one [\"a.txt\", \"b.txt\"] true false\n");
}

#[test]
fn files_in_memory_and_on_disk_agree_about_folders() {
    let dir = std::env::temp_dir().join(format!("monty-folders-{}", std::process::id()));
    let source = format!(
        "fn told(at: str) -> bool[] {{
  Fs.write(\"${{at}}/a/b.txt\", \"one\")
  return [\"${{at}}/a/b.txt\", \"${{at}}/a\", \"${{at}}/a/\", \"${{at}}/b\", \"${{at}}/a/b\"].map(fn(p: str) => Fs.exists(p))
}}
print(told(\"{0}\"))
provide MemFs(Map()) {{ print(told(\"{0}\")) }}",
        dir.display()
    );
    let mut p = program();
    let shown = p.captured(|p| shown(p, &source)).1;
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(shown, "[true, true, true, false, false]\n".repeat(2));
}

#[test]
fn files_in_memory_are_the_map_that_was_given() {
    let source = "let held: Map[str, str] = Map()
provide MemFs(held) { Fs.write(\"a.txt\", \"one\") }
print(held)";
    let mut p = program();
    let shown = p.captured(|p| shown(p, source)).1;
    assert!(shown.contains("a.txt") && shown.contains("one"), "{shown}");
}

#[test]
fn a_native_does_not_go_around_a_provider() {
    let source = "use \"sqlite\"
provide MemFs({}) { sqlite.open(\"x.db\") }";
    let got = run(source);
    assert!(got.contains("sqlite.open works on the real disk, and Fs is answered by MemFs here"), "{got}");
}

#[test]
fn a_run_past_its_limit_stops_at_the_line_it_had_reached() {
    let mut p = program();
    p.limit(Some(Duration::from_millis(80)));
    let mut stopped = |source: &str| {
        let began = std::time::Instant::now();
        let got = shown(&mut p, source);
        assert!(began.elapsed() < Duration::from_secs(2), "{source}");
        got
    };
    let late = |line: u32| format!("error (line {line}): this took longer than 0.08s");
    assert_eq!(stopped("let n = 0\nwhile true {\n  n = n + 1\n}"), late(3));
    assert_eq!(stopped("let a = 1\nClock.sleep(30s)"), late(2));
    assert_eq!(stopped("fn slow(n: num) -> num => if n < 2 { 1 } else { slow(n - 1) + slow(n - 2) }\n\nslow(90)"), late(1));
    assert_eq!(stopped("\nfor s in serve(47393) { print(s) }"), late(2));
    assert_eq!(stopped("use \"sys\"\nsys.sh(\"sleep 30\")"), late(2));
    // A program cannot catch it and carry on.
    assert_eq!(stopped("assert fails { Clock.sleep(30s) }\nClock.sleep(30s)"), late(1));
    assert_eq!(stopped("1 + 1"), "2");
    p.limit(None);
    assert_eq!(shown(&mut p, "Clock.sleep(0.2s)\n3"), "3");
}

#[test]
fn deep_recursion_is_an_error() {
    let got = run("fn down(n: num) -> num => 1 + down(n + 1)\ndown(0)");
    assert!(got.starts_with("error (line 1)"), "{got}");
    let got = run("fn down(n: num) -> num => [n].map(fn(x: num) => down(x + 1)).sum()\ndown(0)");
    assert!(got.starts_with("error (line 1)"), "{got}");
}

#[test]
fn two_programs_talk_over_a_socket() {
    let port = 47391;
    let server = std::thread::spawn(move || {
        run(&format!(
            "let heard: str[] = []
for sock in serve({port}).take(1) {{
  heard.push(sock.read_line() ?? \"\")
  sock.send(\"3\\nabc\")
  sock.send_raw([0, 255])
  sock.close()
}}
heard"
        ))
    });
    std::thread::sleep(Duration::from_millis(300));
    let client = run(&format!(
        "let sock = connect(\"127.0.0.1\", {port}, timeout: 5s)
sock.send(\"héllo\\n\")
let size = num(sock.read_line() ?? \"0\")
let got = (sock.read(size), sock.read_raw(2), sock.read_line())
sock.close()
got"
    ));
    assert_eq!(client, r#"("abc", [0, 255], missing)"#);
    assert_eq!(server.join().unwrap(), r#"["héllo"]"#);
}

#[test]
fn c_writes_through_a_cell() {
    let source = "foreign \"c\" { fn strtol(text: cstr, rest: out, base: i32) -> i64 }
let rest = cell()
(strtol(\"42abc\", rest, 10), is_null(cell_ptr(rest)), cell_str(cell()), strtol(base: 16, text: \"ff\", rest: rest))";
    assert_eq!(run(source), "(42, false, missing, 255)");
}

#[test]
fn c_calls_back_and_a_failure_waits_until_it_is_done() {
    let block = "foreign \"c\" {
  fn bsearch(key: cstr, from: cstr, count: i64, size: i64, order: fn(ptr, ptr) -> i32) -> ptr
}
let asked = 0
";
    let found = "let at = bsearch(\"k\", \"abc\", 3, 1, fn(a: ptr, b: ptr) -> num {
  asked = asked + 1
  return 1
})
(asked, is_null(at))";
    assert_eq!(run(&format!("{block}{found}")), "(2, true)");
    let failed = "bsearch(\"k\", \"abc\", 3, 1, fn(a: ptr, b: ptr) -> num { fail(\"boom\") })";
    let got = run(&format!("{block}{failed}"));
    assert!(got.contains("boom (raised inside a callback given to bsearch)"), "{got}");
}

#[test]
fn a_foreign_block_names_the_line_that_is_wrong() {
    let got = run("foreign \"c\" {\n  fn abs(i32) -> i32\n  fn no_such_thing(i32) -> i32\n}");
    assert!(got.starts_with("error (line 3): c does not export 'no_such_thing'"), "{got}");
    let got = run("foreign \"nosuchlib\" { fn f(i32) -> i32 }");
    assert!(got.contains("cannot find the library 'nosuchlib'"), "{got}");
}

#[test]
fn a_secure_socket_refuses_a_server_that_is_not_one() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::Write;
        let (mut socket, _) = listener.accept().unwrap();
        socket.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").unwrap();
    });
    let got = run(&format!("connect(\"127.0.0.1\", {port}, timeout: 2s, tls: true)"));
    assert!(got.contains(&format!("could not secure the connection to 127.0.0.1:{port}")), "{got}");
}

#[test]
fn pictures_are_read_from_png_and_jpeg() {
    let source = "let note = image(\"../../examples/note.png\")
let bus = image(\"../../examples/bus.jpg\")
(note.width, note.height, bus.width, bus.height, note[0, 0])";
    assert_eq!(run(source), "(800, 400, 810, 1080, #ffffff)");
}

#[test]
fn a_layer_goes_by_the_names_and_defaults_of_its_service() {
    let dir = std::env::temp_dir().join(format!("monty-layers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let names = "let usual = \"you\"\nservice Greeter { fn greet(name: str = usual, mark: str = \".\") -> str }\nfn hello() -> str => Greeter.greet()";
    std::fs::write(dir.join("names.mt"), names).unwrap();
    let source = "use \"./names\"
layer Loud: names.Greeter { fn greet(name: str, mark: str) -> str => \"HEY \" + name + mark }
let out: str[] = []
provide Loud { out = [names.hello(), names.Greeter.greet(\"Ada\"), names.Greeter.greet(mark: \"!\")] }
out";
    let mut p = Program::new(Some(dir.join("main.mt")), &[]);
    assert_eq!(shown(&mut p, source), r#"["HEY you.", "HEY Ada.", "HEY you!"]"#);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pattern_may_take_the_name_it_reads() {
    for (source, says) in [
        ("fn f(b: num) -> num { if true { let [b] = [b + 1] return b } return 0 }\nf(1)", "2"),
        ("fn f(b: num) -> num { if true { let [b] = [b + 1] let g = fn() { b = b * 10 } g() return b } return 0 }\nf(1)", "20"),
        ("fn f(a: num) -> num { if true { let {a, b} = {a: a + 1, b: a + 2} return a * 10 + b } return 0 }\nf(1)", "23"),
        ("fn f() -> num { let a = [1, 2] let [b, a] = a return b * 10 + a }\nf()", "12"),
        ("fn f() -> num { let a = [3, 4] if true { let [a, b] = a return a * 10 + b } return 0 }\nf()", "34"),
        ("let n = 1\nif true { let [n] = [n + 1] print(n) }\nn", "1"),
    ] {
        assert_eq!(run(source), says, "{source}");
    }
}

#[test]
fn a_function_with_too_many_parameters_is_refused() {
    let names: Vec<_> = (0..70_000).map(|i| format!("p{i}: num")).collect();
    let says = run(&format!("fn f({}) -> num => 1", names.join(", ")));
    assert!(says.contains("holds too many values"), "{says}");
}

#[test]
fn padding_that_cannot_fit_in_memory_stops_the_program() {
    for call in ["pad_start(1e11)", "pad_end(1e15, \"é\")"] {
        let says = run(&format!("\"a\".{call}"));
        assert!(says.contains("does not fit in memory"), "{call} {says}");
    }
    assert_eq!(run("\"abc\".pad_start(2) + \"a\".pad_end(3, \"é\")"), "\"abcaéé\"");
}

/// Two services, a layer that numbers its answers, and a list of what was
/// said, for the programs below.
const LAYERS: &str = "service S { fn f() -> num }
service Z { fn z() -> num }
layer L(n: num): S { fn f() -> num => n }
layer M(n: num): Z { fn z() -> num => n }
layer Plus: S { fn f() -> num => S.f() + 100 }
fn far() -> num => S.f()
";

#[test]
fn a_closure_keeps_the_layers_it_was_made_under() {
    for (source, says) in [
        ("let h = provide L(1) { fn() => S.f() }\nh()", "1"),
        // Through a function that says nothing of a layer.
        ("let h = provide L(1) { fn() => far() }\nh() + h()", "2"),
        // The caller's own layer wins.
        ("let h = provide L(1) { fn() => S.f() }\nprovide L(2) { h() }", "2"),
        // And only for what it answers.
        ("let h = provide L(1), M(5) { fn() => S.f() * 10 + Z.z() }\nprovide L(2) { h() }", "25"),
        ("let h = provide L(1), M(5) { fn() => S.f() * 10 + Z.z() }\nprovide M(6) { h() }", "16"),
        // The caller is back under its own layers afterwards.
        ("let h = provide L(1) { fn() => S.f() }\nprovide L(2) { [h(), S.f(), h()] }", "[2, 2, 2]"),
        ("let h = provide M(5) { fn() => Z.z() }\nprovide L(2) { [h(), S.f()] }", "[5, 2]"),
        // A closure made while another runs keeps what that one had.
        ("let h = provide L(1) { fn() => fn() => S.f() }\nlet g = h()\ng()", "1"),
        ("let h = provide L(1) { fn() => fn() => S.f() }\nlet g = provide L(2) { h() }\ng()", "2"),
        // A function declared inside, which calls itself.
        (
            "fn make() -> fn(num) -> num {\n  fn down(n: num) -> num { if n == 0 { return S.f() } return down(n - 1) }\n  \
             return down\n}\nlet h = provide L(3) { make() }\nh(50)",
            "3",
        ),
        // A generator, whichever side of the provider it starts on.
        ("let h = provide L(1) { fn() { yield S.f() yield S.f() + 1 } }\nh().collect()", "[1, 2]"),
        ("let h = provide L(1) { fn() { yield S.f() } }\nlet s = provide L(2) { h() }\ns.collect()", "[2]"),
        // A layer's own operation, and a closure one gives away.
        ("let h = provide L(1) { provide Plus { fn() => S.f() } }\nh()", "101"),
        (
            "service Shop { fn price() -> fn() -> num }\nlayer Open: Shop { fn price() -> fn() -> num => fn() => S.f() }\n\
             let h = provide L(4) { provide Open { Shop.price() } }\nh()",
            "4",
        ),
        // A layer still runs under what it was provided under, whoever calls.
        (
            "layer Pair: Z { fn z() -> num => S.f() * 2 }\nlet h = provide L(3), Pair { fn() => Z.z() }\n\
             provide L(1) { h() }",
            "6",
        ),
        // An operation as a value.
        ("let h = provide L(7) { S.f }\nh()", "7"),
        // Handed to a builtin.
        ("let h = provide L(7) { fn(x: num) => x + S.f() }\n[1, 2].map(h)", "[8, 9]"),
    ] {
        assert_eq!(run(&format!("{LAYERS}{source}")), says, "{source}");
    }
}

#[test]
fn an_error_in_a_closure_puts_the_layers_back() {
    let source = "let h = provide L(1) { fn() -> num { if S.f() == 1 { fail(\"stop\") } return 0 } }
provide M(6) {
  let g = fn() => Z.z()
  assert fails { h() }
  provide M(7) { [Z.z(), g(), provide M(8) { g() }] }
}";
    assert_eq!(run(&format!("{LAYERS}{source}")), "[7, 7, 8]");
}

#[test]
fn a_default_layer_does_not_keep_its_first_caller() {
    let source = "service D default Usual { fn d() -> num }
layer Usual: D { fn d() -> num => S.f() }
let first = provide L(1) { D.d() }
[first, provide L(2) { D.d() }]";
    assert_eq!(run(&format!("{LAYERS}{source}")), "[1, 2]");
}

#[test]
fn closures_that_call_each_other_do_not_pile_up_layers() {
    let source = "let a = provide L(1) { fn(n: num) -> num => if n == 0 { S.f() } else { b(n - 1) } }
let b = provide M(2) { fn(n: num) -> num => if n == 0 { Z.z() } else { a(n - 1) } }
[a(2000), a(2001)]";
    // `b` is reached through a name a function above it may not read yet.
    let source = source.replace("let a", "let hold: (fn(num) -> num)[] = []\nlet a").replace("b(n - 1)", "hold[0](n - 1)");
    assert_eq!(run(&format!("{LAYERS}{source}").replace("\n[a(2000)", "\nhold.push(b)\n[a(2000)")), "[1, 2]");
}

#[test]
fn a_table_of_rows_has_the_columns_of_their_type() {
    let head = "type T = {a: num, c: str}\nlet wide = {b: true, c: \"x\", a: 2}\nlet narrow = {a: 1, c: \"y\"}\n";
    for (source, says) in [
        ("let xs: T[] = [wide, narrow]\nlet t = Table(xs)\n[t.a.list(), [len(t), len(fields(t))]]", "[[2, 1], [2, 2]]"),
        ("let xs: T[] = [narrow, wide]\nfields(Table(xs))", r#"["a", "c"]"#),
        ("let xs: T[] = [wide]\nfields(xs |> Table())", r#"["c", "a"]"#),
        ("let xs: T[] = [wide]\nlet t = Table(xs)\nt.push(narrow)\nt.a.sum()", "3"),
        ("let xs: T[] = []\nlet t = Table(xs)\nt.push(wide)\nfields(t)", r#"["c", "a"]"#),
        ("fn all[R](xs: R[]) -> Table[R] => Table(xs)\nfields(all([narrow]))", r#"["a", "c"]"#),
    ] {
        assert_eq!(run(&format!("{head}{source}")), says, "{source}");
    }
}

#[test]
fn a_walk_ends_where_the_list_did_when_it_began() {
    for (call, says) in [
        ("xs.map(fn(x: num) -> num { xs.push(x) return x })", "[3, 1, 2]"),
        ("xs.filter(fn(x: num) -> bool { xs.push(x) return x > 1 })", "[3, 2]"),
        ("xs.reduce(fn(a: num, x: num) -> num { xs.push(x) return a + x }, 0)", "6"),
        ("xs.find(fn(x: num) -> bool { xs.push(9) return x == 9 })", "missing"),
        ("xs.any(fn(x: num) -> bool { xs.push(9) return x == 9 })", "false"),
        ("xs.all(fn(x: num) -> bool { xs.push(9) return x < 9 })", "true"),
        ("xs.count(fn(x: num) -> bool { xs.push(x) return true })", "3"),
        ("xs.flat_map(fn(x: num) -> num[] { xs.push(x) return [x, x] })", "[3, 3, 1, 1, 2, 2]"),
        ("xs.sort(by: fn(x: num) -> num { xs.push(x) return x })", "[1, 2, 3]"),
        ("xs.unique(by: fn(x: num) -> num { xs.push(x) return 0 })", "[3]"),
        ("xs.chunk(by: fn(x: num) -> bool { xs.push(x) return x > 2 })", "[[3], [1, 2]]"),
        ("xs.sum_by(fn(x: num) -> num { xs.push(x) return x })", "6"),
        ("xs.min_by(fn(x: num) -> num { xs.push(0) return x })", "1"),
        ("t.map(fn(r: {a: num}) -> num { t.push({a: 9}) return r.a }).list()", "[3, 1]"),
        ("len(t.filter(fn(r: {a: num}) -> bool { t.push({a: 9}) return true }))", "2"),
        ("t.sort(by: fn(r: {a: num}) -> num { t.push({a: 0}) return r.a }).a.list()", "[1, 3]"),
        ("len(t.group_by(fn(r: {a: num}) -> num { t.push({a: 9}) return r.a }))", "2"),
    ] {
        let mut p = program();
        p.limit(Some(Duration::from_secs(5)));
        assert_eq!(shown(&mut p, &format!("let xs = [3, 1, 2]\nlet t = Table([{{a: 3}}, {{a: 1}}])\n{call}")), says, "{call}");
    }
}

#[test]
fn one_value_that_is_not_a_number_decides_a_minimum() {
    let nan = "let nan = 0 * 1e999\n";
    for (source, says) in [
        ("[min(nan, 1), min(1, nan), max(nan, 1), max(1, nan)]", "[nan, nan, nan, nan]"),
        ("[[2, nan, 1].min(), [nan, 1].max(), [1, nan].max()]", "[nan, nan, nan]"),
        ("[Column([2, nan, 1]).min(), Column([1, nan, 3]).max()]", "[nan, nan]"),
        ("[2, nan, 1].min_by(fn(x: num) => x)", "nan"),
        ("[3, nan, 1].sort()", "[1, 3, nan]"),
        ("[3, nan, 1].sort(desc: true)", "[nan, 3, 1]"),
        ("[min(2, 1), max(2, 1)]", "[1, 2]"),
    ] {
        assert_eq!(run(&format!("{nan}{source}")), says, "{source}");
    }
}

#[test]
fn an_interval_without_an_end_is_refused_where_it_is_made() {
    for source in ["1 to 1e999", "-1e999 to 1", "-1e308 to 1e308", "uniform(0, 1e999)", "gauss(0, 1e999)", "gauss(1e999, 1)"] {
        let says = run(&format!("print(\"before\")\nlet d = {source}\nmean(d)"));
        assert!(says.starts_with("error (line 2)") && says.contains("finite"), "{source}: {says}");
    }
}

#[test]
fn a_spread_copies_the_fields_its_type_lists() {
    let head = "type A = {a: num}\ntype B = {b: num}\nlet a: A = {a: 1}\nlet wide = {b: 2, a: \"x\"}\nlet b: B = wide\n";
    for (source, says) in [
        ("let q = {...a, ...b}\n[q.a + 1, q.b]", "[2, 2]"),
        ("let q = {...b, ...a}\n[q.a + 1, q.b]", "[2, 2]"),
        ("fields({...b, c: 1})", r#"["b", "c"]"#),
        // The type it has where it is spread is the one that counts.
        ("fields({...wide})", r#"["b", "a"]"#),
        ("fn f(x: B) => {...x}\nfields(f(wide))", r#"["b"]"#),
        ("fields({...{b: 1, a: 2}, b: 3})", r#"["b", "a"]"#),
        ("type P = B where it.b > 0\nlet p: P = {b: 2, a: \"x\"} as P\nfields({...p})", r#"["b"]"#),
        ("type T = {v: num, next: T?}\nlet w = {v: 1, next: missing, z: 3}\nlet t: T = w\nfields({...t})", r#"["v", "next"]"#),
        ("let {...rest} = b\nfields({...rest})", r#"["b"]"#),
    ] {
        assert_eq!(run(&format!("{head}{source}")), says, "{source}");
    }
}

#[test]
fn a_loop_covers_what_was_there_when_it_began() {
    assert_eq!(run("let xs = [1, 2]\nfor x in xs { xs.push(x * 10) }\nxs"), "[1, 2, 10, 20]");
    assert_eq!(run("let t = Table([{x: 1}])\nfor r in t { t.push({x: r.x + 1}) }\nlen(t)"), "2");
    // It reads each element as it gets there.
    assert_eq!(run("let xs = [1, 2]\nlet got = []\nfor x in xs { xs[1] = 7\ngot.push(x) }\ngot"), "[1, 7]");
    assert_eq!(run("let m = {\"a\": 1} as Map[str, num]\nfor k in m { m[k + \"b\"] = 1 }\nlen(m)"), "2");
}

#[test]
fn a_function_may_be_longer_than_a_short_jump() {
    let arms: String = (0..60_000).map(|i| format!("{i} => {}\n", i + 1)).collect();
    let mut p = program();
    assert_eq!(shown(&mut p, &format!("fn next(n: num) -> num => match n {{\n{arms}_ => -1 }}")), "nothing");
    assert_eq!(shown(&mut p, "[next(0), next(21_845), next(59_999), next(60_000)]"), "[1, 21846, 60000, -1]");
    let body = "if n > 1 { n = n - 1 }\n".repeat(20_000);
    let long = format!("fn f(n: num) -> num {{\nfor i in [1, 2] {{\nfor j in range(2) {{\nif n < 0 {{ return n }}\n{body}}}\n}}\nreturn n\n}}");
    assert_eq!(shown(&mut p, &long), "nothing");
    assert_eq!(shown(&mut p, "f(100_000)"), "20000");
}

#[test]
fn an_average_is_the_same_wherever_it_is_asked_for() {
    let same = "use \"stats\"\nlet xs = [0.1, 0.7, 1000000000, 3.3]\nlet c = Column(xs)\n\
        [mean(xs), xs.mean(), mean(c), c.mean()].all(fn(m) => m == stats.mean(xs)) and \
        [sd(xs), xs.sd(), sd(c), c.sd()].all(fn(s) => s == stats.sd(xs)) and xs.median() == stats.median(xs)";
    assert_eq!(run(same), "true");
    // The squares of 1 to 4 about 2.5 come to 5, over n - 1.
    assert_eq!(run("sd([1, 2, 3, 4]) ** 2 near 5 / 3"), "true");
    assert_eq!(run("mean([])"), "error (line 1): mean wants at least 1 value, got 0");
    assert_eq!(run("sd([1])"), "error (line 1): sd wants at least 2 values, got 1");
    assert_eq!(run("[4, 1, 3, 2].median()"), "2.5");
}

#[test]
fn a_function_over_a_distribution_stays_paired_with_it() {
    let d = "use \"math\"\nlet d = 1 to 3\n";
    assert_eq!(run(&format!("{d}sd(d.map(math.log) - d.map(math.log))")), "0");
    assert_eq!(run(&format!("{d}let twice = d.map(fn(x) => x * 2) - d * 2\n[mean(twice), sd(twice)]")), "[0, 0]");
    assert_eq!(run("seed(1)\nlet share = p((0 to 1).map(fn(x) => x > 2))\nshare < 0.01"), "true");
    assert_eq!(run("let x: Dist[num] = 3\nmean(x.map(fn(v) => v + 1))"), "4");
}

#[test]
fn a_function_never_sees_a_sample_the_evidence_ruled_out() {
    let logs = "use \"math\"\nlet d = gauss(0, 1)\nlet above = d | d > 0\n";
    assert_eq!(run(&format!("{logs}let l = above.map(math.log)\nmean(l) < 0 and sd(l) < 2")), "true");
    assert!(run(&format!("{logs}d.map(math.log)")).contains("is undefined"));
    assert!(run(&format!("{logs}(d | d > 100).map(math.log)")).contains("zero weight"));
}

#[test]
fn lists_pair_number_and_group_their_elements() {
    assert_eq!(run("[1, 2].zip([\"a\", \"b\"]).map(fn(p) => p[1])"), "[\"a\", \"b\"]");
    assert_eq!(run("[1, 2].zip([1])"), "error (line 1): zip wants two lists of one length, got 2 and 1");
    assert_eq!(run("let out: num[] = []\nfor {at, value} in [5, 6].enumerate() { out.push(at * value) }\nout"), "[0, 6]");
    assert_eq!(run("let g = [1, 2, 3].group_by(fn(x) => x % 2)\n[g[1], g[0]]"), "[[1, 3], [2]]");
    assert_eq!(run("let m: Map[str, num] = {a: 1}\nm[\"b\"] = 2\nm.items().map(fn(p) => p[0])"), "[\"a\", \"b\"]");
    let mixed = "seed(3)\nlet a = range(50).shuffle()\nseed(3)\nlet b = range(50).shuffle()\n";
    assert_eq!(run(&format!("{mixed}a == b and a != range(50) and a.sort() == range(50)")), "true");
}

#[test]
fn a_sheet_read_as_text_is_told_about_csv() {
    let said = run("type R = {a: num}\nprovide MemFs({\"x.csv\": \"a\\n1\\n\"}) { read(\"x.csv\") as Table[R] }");
    assert!(said.contains("use \"csv\", then csv.typed(\"x.csv\""), "{said}");
}

#[test]
fn a_draw_from_a_fresh_distribution_follows_its_law() {
    let many = |d: &str| format!("seed(4)\nlet xs = range(20000).map(fn(_) => sample({d}))\n");
    assert_eq!(run(&(many("gauss(3, 2)") + "xs.mean() near 3 within 0.06 and xs.sd() near 2 within 0.05")), "true");
    // A uniform's standard deviation is its width over the root of 12.
    assert_eq!(run(&(many("uniform(0, 1)") + "xs.mean() near 0.5 within 0.01 and xs.sd() near 0.2887 within 0.005")), "true");
    assert_eq!(run(&(many("choice([1, 2, 3])") + "xs.tally().all(fn(t) => t.count near 6667 within 250)")), "true");
    assert_eq!(run(&(many("bernoulli(0.3)") + "xs.count(fn(x) => x) near 6000 within 250")), "true");
    // One that evidence weights is still asked as a whole.
    assert_eq!(run("seed(4)\nlet d = gauss(0, 1)\nlet up = d | d > 1\nrange(200).all(fn(_) => sample(up) > 1)"), "true");
}

#[test]
fn a_join_pairs_every_row_that_shares_a_key() {
    let two = "let s = Table({site: [\"a\", \"b\", \"c\"], ph: [6, 7, 8]})\nlet u = Table({site: [\"b\", \"a\", \"b\"], rain: [1, 2, 3]})\n";
    let said = |call: &str| run(&format!("{two}{call}"));
    assert_eq!(said("s.join(u, on: \"site\")"), "Table{site: [\"a\", \"b\", \"b\"], ph: [6, 7, 7], rain: [2, 1, 3]}");
    assert_eq!(
        said("s.left_join(u, on: \"site\")"),
        "Table{site: [\"a\", \"b\", \"b\", \"c\"], ph: [6, 7, 7, 8], rain: [2, 1, 3, missing]}"
    );
    let empty = "let none: Table[{site: str, wind: num}] = Table()\n";
    assert_eq!(said(&format!("{empty}[len(s.join(none, on: \"site\")), len(none.join(s, on: \"site\"))]")), "[0, 0]");
    assert_eq!(said(&format!("{empty}s.left_join(none, on: \"site\").wind.list()")), "[missing, missing, missing]");
    assert_eq!(said(&format!("{empty}none.left_join(s, on: \"site\").ph.list()")), "[]");
}

#[test]
fn running_totals_sets_and_fixed_decimals() {
    assert_eq!(run("let xs = range(10).map(fn(_) => 0.1)\nxs.cumsum()[-1] == xs.sum() and Column(xs).cumsum().list() == xs.cumsum()"), "true");
    assert_eq!(run("[2, 3, 4].scan(fn(total, x) => total * x, 1)"), "[2, 6, 24]");
    let sets = "let a = Set([1, 2, 3])\nlet b = Set([2, 3, 4])\n";
    assert_eq!(run(&format!("{sets}a.union(b)")), "Set{1, 2, 3, 4}");
    assert_eq!(run(&format!("{sets}a.intersect(b)")), "Set{2, 3}");
    assert_eq!(run(&format!("{sets}a.difference(b)")), "Set{1}");
    assert_eq!(run("[str(3.1, 2), str(-0.001, 2), str(2 / 3, 4), str(5, 0)]"), "[\"3.10\", \"0.00\", \"0.6667\", \"5\"]");
    assert!(run("str(3.1, 2.5)").contains("str wants a whole number of places from 0 to 300, got 2.5"));
    assert_eq!(run("[6.02e23, 1e20, 2 ** 80]"), "[6.02e+23, 100000000000000000000, 1.20893e+24]");
    assert_eq!(run("Table({x: [1, 2]}).with(kind: \"a\").kind.list()"), "[\"a\", \"a\"]");
}

#[test]
fn a_fractional_step_says_how_to_make_a_grid() {
    assert!(run("range(0, 1, 0.25)").contains("range(n).map(fn(i) => i * 0.25)"));
    assert_eq!(run("range(5).map(fn(i) => i * 0.25)"), "[0, 0.25, 0.5, 0.75, 1]");
}

#[test]
fn a_sort_by_a_truth_value_puts_false_first_and_keeps_the_rest_in_order() {
    assert_eq!(run("[5, 1, 4, 2].sort(by: fn(x) => x > 3)"), "[1, 2, 5, 4]");
    assert_eq!(run("[5, 1, 4, 2].sort(by: fn(x) => x > 3, desc: true)"), "[5, 4, 1, 2]");
    assert_eq!(run("[5, 1, 4, 2].sort(by: fn(x) => (x > 3, x))"), "[1, 2, 4, 5]");
    assert_eq!(run("Table({x: [3, 1, 2]}).sort(by: fn(r) => r.x > 2).x.list()"), "[1, 2, 3]");
}

#[test]
fn a_table_written_with_a_gap_keeps_it() {
    let t = "let t = Table([{x: 1, k: \"a\"}, {x: missing, k: \"b\"}, {x: 5, k: \"c\"}])\n";
    assert_eq!(run(&format!("{t}t.x.list()")), "[1, missing, 5]");
    assert_eq!(run(&format!("{t}t[t.x != missing].x.mean()")), "3");
    assert_eq!(run(&format!("{t}t.map(fn(r) => r.x ?? 0).list()")), "[1, 0, 5]");
}

#[test]
fn what_an_assert_proved_runs() {
    let s = "type S = {x: num?}\nfn find(n: num) -> S? { return if n > 0 { {x: n} } else { missing } }\n";
    let f = "fn f(n: num) -> num {\n  let s = find(n)\n  assert s != missing and s.x != missing\n  return s.x + 1\n}\n";
    assert_eq!(run(&format!("{s}{f}f(2)")), "3");
    assert!(run(&format!("{s}{f}f(0)")).starts_with("error"));
}

#[test]
fn json_given_the_text_itself_says_which_call_reads_text() {
    for tail in ["1]", &"1, ".repeat(2000)] {
        let source = format!("json(\"[{tail}\")");
        let e = run(&source);
        assert!(e.contains("json_text(..)") && e.len() < 250, "{e}");
    }
}

#[test]
fn unicode_offsets_count_characters_and_include_the_end() {
    assert_eq!(run(r#"let s = "aµ水🦀z"
s[-1] == "z" and s[0] == "a" and s[2] == "水" and s[1:4] == "µ水🦀" and s[3:] == "🦀z" and len(s) == 5"#), "true");
}

#[test]
fn distributions_with_shared_draws_keep_separate_weights() {
    assert_eq!(run("seed(4)
let x = uniform(-1, 1)
let lo = given(x, x < 0)
let hi = given(x, x > 0)
let middle = x.median()
let low = lo.quantile(1)
let high = hi.quantile(0)
let ok = range(100).all(fn(_) => sample(lo) < 0 and sample(hi) > 0)
ok and low < 0 and high > 0 and lo.interval().high < 0 and hi.median() > 0 and x.median() == middle"), "true");
}
