//! What a program can do that its output alone does not show.

use monty_vm::{Program, Stop, Value};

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
        std::thread::sleep(std::time::Duration::from_millis(100));
        monty_vm::interrupt();
    });
    assert!(matches!(p.run("let n = 0\nwhile true { n = n + 1 }"), Err(Stop::Interrupted)));
    assert_eq!(shown(&mut p, "n > 0"), "true");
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
    std::thread::sleep(std::time::Duration::from_millis(300));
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
