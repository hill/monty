//! Services, the layers that answer them, and what a function needs.

mod common;

use common::{check, errors, render, type_of};
use monty_check::Callee;

const USERS: &str = "service Users {\n  fn get(id: num) -> str\n}\n\
    layer Fixed(name: str): Users {\n  fn get(id) => \"${name} ${id}\"\n}\n\
    fn greet(id: num) => \"hello ${Users.get(id)}\"\nfn twice(id: num) -> str { return greet(id) + greet(id) }\n";

fn users(rest: &str) -> String {
    render(&check(&format!("{USERS}{rest}")).0)
}

#[test]
fn a_function_carries_what_it_reaches() {
    assert_eq!(type_of(USERS, "twice"), "fn(id: num) -> str needs { Users }");
    let source = "fn load(p: str) => read(p)\nfn both(p: str) { print(load(p), Clock.now()) }";
    assert_eq!(type_of(source, "both"), "fn(p: str) -> nil needs { Clock, Fs }");
}

#[test]
fn mutual_recursion_settles() {
    let source = "fn a(n: num) -> num { if n > 0 { return b(n - 1) }\n return 0 }\n\
        fn b(n: num) -> num { print(read(\"x\"))\n return a(n) }";
    assert_eq!(type_of(source, "a"), "fn(n: num) -> num needs { Fs }");
}

#[test]
fn a_service_nothing_provides_is_refused_with_its_path() {
    assert!(users("twice(1)").contains("(line 9, col 1): nothing provides Users, reached through twice -> greet"));
    assert_eq!(users("provide Fixed(\"Ada\") { twice(1) }"), "");
    assert!(users("test \"t\" {\n  assert twice(1) == \"\"\n}").contains("nothing provides Users"));
}

#[test]
fn a_closure_hides_nothing() {
    assert!(users("[1].map(fn(i) => greet(i))").contains("nothing provides Users"));
    assert!(users("[1].map(greet)").contains("nothing provides Users"));
    // Giving a function a name uses nothing until the name is used.
    assert_eq!(users("let f = fn(i: num) => greet(i)\nprovide Fixed(\"a\") { f(1) }"), "");
    assert!(users("let f = fn(i: num) => greet(i)\nf(1)").contains("(line 10, col 1)"));
}

#[test]
fn a_provide_block_covers_only_itself() {
    let got = users("provide Fixed(\"a\") { greet(1) }\ngreet(2)");
    assert_eq!(got.matches("nothing provides").count(), 1);
    assert!(got.contains("(line 10, col 1)"));
}

#[test]
fn a_default_answers_and_brings_its_own_needs() {
    let base = "service A { fn a() -> num }\nservice B default Live { fn b() -> num }\n\
        layer Live: B { fn b() => A.a() }\nlayer One: A { fn a() => 1 }\nfn use_b() -> num { return B.b() }\n";
    let found = errors(&format!("{base}use_b()"));
    assert_eq!(found, ["nothing provides A, reached through use_b -> the default for B"]);
    assert!(errors(&format!("{base}provide One {{ use_b() }}")).is_empty());
    assert!(errors(&format!("{base}fn inner() -> num {{ return provide One {{ use_b() }} }}\ninner()")).is_empty());
}

#[test]
fn a_written_needs_is_a_promise() {
    let source = "fn load() -> str needs {} { return read(\"x\") }";
    let (out, _) = check(source);
    assert_eq!(
        render(&out),
        "error (line 1, col 4): load reaches Fs, and its needs does not list it\n  try: needs { Fs }\n"
    );
    assert!(errors("fn load() -> str needs { Fs, Net } { return read(\"x\") }").is_empty());
    assert_eq!(errors("fn f() needs { Nope } { }"), ["unknown service 'Nope'"]);
}

#[test]
fn a_layer_answers_exactly_its_service() {
    let base = "service A {\n  fn a(n: num) -> num\n  fn b() -> str\n}\n";
    let found = errors(&format!("{base}layer L: A {{ fn a(n) => n\n fn c() => 1 }}"));
    assert_eq!(found, ["A has no operation 'c'", "layer L does not answer 'b' of A"]);
    let found = errors(&format!("{base}layer L: A {{ fn a(n) => \"x\"\n fn b() => \"\" }}"));
    assert_eq!(found, ["return type mismatch, this function returns num, got str"]);
    assert_eq!(errors(&format!("{base}A.zip()")), ["A has no operation 'zip'"]);
    assert!(errors(&format!("{base}provide A {{ 1 }}"))[0].starts_with("A is a service"));
}

#[test]
fn a_layer_may_wrap_the_service_it_answers() {
    let logged = "layer Logged: Users {\n  fn get(id) {\n    print(id)\n    return Users.get(id)\n  }\n}\n";
    assert_eq!(users(&format!("{logged}provide Fixed(\"a\"), Logged {{ greet(1) }}")), "");
    let alone = users(&format!("{logged}provide Logged {{ greet(1) }}"));
    assert!(alone.contains("nothing provides Users"), "{alone}");
}

#[test]
fn the_host_answers_its_own_services() {
    assert!(errors("print(read(\"x\"), Clock.now(), Random.next())").is_empty());
    assert!(errors("provide MemFs({\"a.txt\": \"hi\"}) { read(\"a.txt\") }").is_empty());
    assert_eq!(errors("provide MemFs({\"a\": 1}) { 2 }"), ["the file 'a' wants its text, got num"]);
    // A stand-in for the host may answer only part of it.
    assert!(errors("layer Quiet: Fs { fn read(path) => \"\" }\nprovide Quiet { files(\"*\") }").is_empty());
}

#[test]
fn an_operation_is_handed_over_by_service_and_name() {
    let (out, _) = check(&format!("{USERS}provide Fixed(\"a\") {{ Users.get(1) }}"));
    let ops: Vec<_> = out.calls.values().filter(|c| matches!(c, Callee::Op { .. })).collect();
    assert_eq!(ops.len(), 2);
    assert_eq!(*ops[0], Callee::Op { service: "Users".into(), op: "get".into() });
}

#[test]
fn attributes_say_something_or_are_refused() {
    let route = |a: &str| errors(&format!("service S {{\n  {a}\n  fn user(id: num) -> str\n}}"));
    assert!(route("@get(\"/users/{id}\")").is_empty());
    assert_eq!(route("@get(\"/users/{who}\")"), ["user has no parameter 'who' for the path to fill"]);
    assert_eq!(route("@post(3)"), ["@post wants one path that starts with /"]);
    assert_eq!(route("@patch(\"/x\")"), ["@patch means nothing above an operation"]);
    assert!(errors("@derive(Row, Csv)\ntype T = {id: num}").is_empty());
    assert!(errors("@derive(Row(table: \"t\"))\ntype T = {id: num}").is_empty());
    assert_eq!(errors("@table(\"t\")\ntype T = {id: num}"), ["@table means nothing above a type"]);
}
