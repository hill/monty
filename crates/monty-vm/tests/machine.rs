//! What a program can do that its output alone does not show.

use monty_vm::{Program, Stop, Value};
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
fn an_interrupt_stops_a_loop_and_the_session_goes_on() {
    let mut p = program();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(100));
        monty_vm::interrupt();
    });
    assert!(matches!(p.run("let n = 0\nwhile true { n = n + 1 }"), Err(Stop::Interrupted)));
    assert_eq!(shown(&mut p, "n > 0"), "true");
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
