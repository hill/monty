//! What `@derive` writes, reached through the name it was written for.

mod common;

use common::{check, check_with, errors, loader, render, type_of};
use monty_check::{Callee, Checker, Type};
use monty_syntax::ast::{Block, ExprKind, Pos, Stmt, StmtKind};
use std::fs;
use std::path::PathBuf;

const ORDER: &str = "use \"sqlite\"\n@derive(Row, Gen)\ntype Order = {id: num?, sku: str}\n";
const USERS: &str = "@derive(Http)\nservice Users {\n  @get(\"/users/{id}\")\n  fn get(id: num) -> str\n}\n\
    layer Fixed: Users { fn get(id) => \"x\" }\n";

fn with(base: &str, rest: &str) -> Vec<String> {
    errors(&format!("{base}{rest}"))
}

fn none() -> Vec<String> {
    vec![]
}

#[test]
fn a_type_leads_to_its_functions_and_stays_a_type() {
    let use_it = "let db = sqlite.memory()\nOrder.create(db)\nlet kept: Order = Order.insert(db, {id: missing, sku: \"a\"})\n\
        let some: Order[] = Order.where(db, \"id = :v\", {v: 1})";
    assert_eq!(with(ORDER, use_it), none());
    assert_eq!(with(ORDER, "Order.insert(sqlite.memory(), 1)"), ["argument wants Order, got num"]);
    assert_eq!(with(ORDER, "Order.nope()"), ["Order has no method 'nope'"]);
    assert_eq!(with(ORDER, "Order.create = 1"), ["cannot assign into the module 'Order'"]);
}

#[test]
fn a_function_above_the_declaration_can_call_in() {
    let source = "use \"sqlite\"\nfn all(db: sqlite.Db) => Order.all(db)\n@derive(Row)\ntype Order = {id: num}\nall";
    assert_eq!(type_of(source, "all"), "fn(db: Db) -> Order[]");
}

#[test]
fn what_a_module_uses_stays_inside() {
    let args = "@derive(Args)\ntype Go = {name: str}\n";
    assert_eq!(with(args, "sys.args()"), ["unknown name 'sys'"]);
    assert_eq!(with(args, "Go.sys"), ["Go has no 'sys'"]);
    assert_eq!(with(USERS, "Users._answer_get"), ["Users has no operation '_answer_get'"]);
    assert_eq!(with(args, "let x: sys.Option = 1").len(), 1);
}

#[test]
fn a_service_leads_to_both() {
    let source = format!("{USERS}use \"http\"\nprovide Fixed {{\n  Users.get(1)\n  Users.handle(http.request(\"GET\", \"/users/1\"))\n}}");
    let (out, _) = check(&source);
    assert_eq!(render(&out), "");
    assert!(out.calls.values().any(|c| *c == Callee::Op { service: "Users".into(), op: "get".into() }));

    // The receiver's type tells the compiler which of the two is meant.
    let tree = monty_derive::parse(&source).expect("it parses");
    let Some(Stmt { kind: StmtKind::Expr(e), .. }) = tree.last() else { panic!("no provide") };
    let ExprKind::Provide(_, body) = &e.kind else { panic!("no provide") };
    let kinds: Vec<_> = body
        .iter()
        .map(|s| {
            let StmtKind::Expr(e) = &s.kind else { panic!("no call") };
            let ExprKind::Method(obj, ..) = &e.kind else { panic!("no method") };
            (matches!(*out.types[&obj.id], Type::Module(_)), out.calls[&e.id].clone())
        })
        .collect();
    assert_eq!(kinds[1], (true, Callee::Value));
    assert!(!kinds[0].0);
}

#[test]
fn needs_are_seen_through_a_module() {
    let call = "use \"http\"\nUsers.handle(http.request(\"GET\", \"/\"))";
    assert_eq!(with(USERS, call), ["nothing provides Users, reached through Users.handle"]);
    let wrapped = format!("{USERS}fn run(port: num) {{ Users.serve(port) }}");
    let run = type_of(&wrapped, "run");
    assert!(run.contains("needs") && run.contains("Users"), "{run}");
    // A remote server answers for the service.
    let remote = "fn far() -> str { return provide Users.client(\"http://x\") { Users.get(1) } }";
    let far = type_of(&format!("{USERS}{remote}"), "far");
    assert!(!far.contains("Users"), "{far}");
}

#[test]
fn a_test_draws_its_cases_and_a_loop_does_not() {
    assert_eq!(with(ORDER, "test \"t\" for o in Order.gen() {\n  assert len(o.sku) >= 0\n}"), none());
    assert_eq!(with(ORDER, "for o in Order.gen() { }"), ["cannot loop over Dist[Order]"]);
}

#[test]
fn a_package_carries_what_it_derived() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("derived");
    fs::create_dir_all(&dir).expect("the folder is made");
    fs::write(dir.join("shop.mt"), format!("{ORDER}{USERS}")).expect("the file is written");
    let run = |rest: &str| {
        let source = format!("use \"./shop\"\nuse \"sqlite\"\nuse \"http\"\n{rest}");
        check_with(loader(), Some(dir.join("main.mt")), &source)
    };
    let (out, _) = run("let o: shop.Order = shop.Order.insert(sqlite.memory(), {id: 1, sku: \"a\"})\n\
        provide shop.Users.client(\"http://x\") { shop.Users.get(1) }\n\
        provide shop.Fixed { shop.Users.handle(http.request(\"GET\", \"/\")) }");
    assert_eq!(render(&out), "");
    let (out, _) = run("shop.Users.handle(http.request(\"GET\", \"/\"))");
    assert_eq!(out.diags[0].message, "nothing provides Users, reached through Users.handle");
    let (out, _) = run("shop.Users._answer_get");
    assert_eq!(out.diags[0].message, "Users has no operation '_answer_get'");
}

/// Puts a mistake into the module a derive wrote.
fn broken(source: &str, extra: &str) -> Block {
    let mut tree = monty_derive::parse(source).expect("it parses");
    let (more, _) = monty_syntax::parse_from(extra, 100_000).expect("it parses");
    for s in &mut tree {
        if let StmtKind::Module { body, .. } = &mut s.kind {
            body.extend(more.clone());
        }
    }
    tree
}

#[test]
fn a_mistake_inside_is_reported_at_the_derive() {
    let tree = broken("let a = 1\n\n@derive(Gen)\ntype A = {x: num}\n", "fn bad() -> num {\n  return \"x\"\n}\nnope");
    let out = Checker::new(None, loader()).check(&tree);
    let Pos { line, .. } = tree.iter().find(|s| matches!(s.kind, StmtKind::Module { .. })).expect("a module").pos;
    assert_eq!(line, 3);
    assert!(out.diags.iter().all(|d| d.line == 3), "{:?}", out.diags);
    let said: Vec<_> = out.diags.iter().map(|d| &*d.message).collect();
    assert_eq!(
        said,
        [
            "what @derive wrote for A does not check: return type mismatch, this function returns num, got str",
            "what @derive wrote for A does not check: unknown name 'nope'",
        ]
    );
    assert!(out.occs.iter().all(|o| &*o.name != "bad"));
}

/// The module's positions start from 1 again, so a function in it can sit
/// where one of the file's does.
#[test]
fn two_functions_at_one_position_stay_apart() {
    let tree = broken(
        "fn aa() -> num { return 1 }\n@derive(Gen)\ntype A = {x: num}\nfn f() { aa() }\nfn g() { A.bb() }",
        "fn bb() { print(read(\"x\")) }",
    );
    let mut checker = Checker::new(None, loader());
    assert_eq!(render(&checker.check(&tree)), "");
    let shown = |n: &str| checker.pretty(&checker.type_of(n).expect("it is there"));
    assert_eq!(shown("f"), "fn() -> nil");
    assert_eq!(shown("g"), "fn() -> nil needs { Fs }");
}

#[test]
fn declaring_a_type_again_forgets_what_was_derived() {
    let mut checker = Checker::new(None, loader());
    let mut enter = |s: &str| {
        let out = checker.check(&monty_derive::parse(s).expect("it parses"));
        out.diags.into_iter().map(|d| d.message).collect::<Vec<_>>()
    };
    assert_eq!(enter("@derive(Gen)\ntype A = {x: num}"), none());
    assert_eq!(enter("A.draw()"), none());
    assert_eq!(enter("type A = {x: str}"), none());
    assert_eq!(enter("A.draw()"), ["unknown name 'A'"]);
}
