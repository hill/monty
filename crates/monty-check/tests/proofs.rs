//! What puts an end to a proof, and what a constrained value, a spread and a
//! layer may not do.

mod common;

use common::{check, check_with, errors};
use monty_check::Loader;
use std::fmt::Write;
use std::time::Instant;

/// The one mistake in a program, and what to try.
fn only(source: &str) -> (String, String) {
    let (out, _) = check(source);
    assert_eq!(out.diags.len(), 1, "{source}\n{:?}", out.diags);
    (out.diags[0].message.clone(), out.diags[0].hint.clone().unwrap_or_default())
}

fn passes(source: &str) {
    assert_eq!(errors(source), Vec::<String>::new(), "{source}");
}

const Q: &str = "type R = {v: num?}\nlet q: R = {v: 1}\n";

#[track_caller]
fn ends(source: &str) {
    let (message, hint) = only(source);
    assert!(message.starts_with("cannot + ") && message.contains('?'), "{source}\n{message}");
    assert!(hint.contains("let "), "{source}\n{hint}");
}

#[test]
fn a_call_that_runs_a_closure_ends_what_it_assigns() {
    let clear = "let x: num? = 1\nlet clear = fn() { x = missing }\n";
    ends(&format!("{clear}if x != missing {{\n clear()\n print(x + 1)\n}}"));
    ends(&format!("{clear}fn go() {{ clear() }}\nif x != missing {{\n go()\n print(x + 1)\n}}"));
    ends(&format!("{clear}fn go(f: fn() -> nil) {{ f() }}\nif x != missing {{\n go(clear)\n print(x + 1)\n}}"));
    ends(&format!("{clear}let held = [clear]\nif x != missing {{\n held[0]()\n print(x + 1)\n}}"));
    ends(&format!("{clear}let held = {{go: clear}}\nif x != missing {{\n held.go()\n print(x + 1)\n}}"));
    ends("let x: num? = 1\nif x != missing {\n [1].each(fn(n) { x = missing })\n print(x + 1)\n}".replace("each", "map").as_str());
    passes(&format!("{clear}if x != missing {{\n print(x + 1)\n clear()\n}}"));
    passes("let x: num? = 1\nlet set = fn() { x = 2 }\nif x != missing {\n set()\n print(x + 1)\n}");
}

#[test]
fn a_function_declared_below_counts_too() {
    ends(&format!("{Q}fn go() {{\n if q.v != missing {{\n  wipe(q)\n  print(q.v + 1)\n }}\n}}\nfn wipe(r: R) {{ again(r) }}\nfn again(r: R) {{ r.v = missing }}\ngo()"));
}

#[test]
fn a_write_to_the_field_of_any_value_ends_a_proof() {
    ends(&format!("{Q}let r = q\nif q.v != missing {{\n r.v = missing\n print(q.v + 1)\n}}"));
    ends(&format!("{Q}let r = q\nif q.v != missing {{\n r[\"v\"] = missing\n print(q.v + 1)\n}}"));
    ends(&format!("{Q}if q.v != missing {{\n let r = q\n q.v = missing\n print(r.v + 1)\n}}"));
    passes(&format!("{Q}let r = q\nif q.v != missing {{\n r.v = 3\n print(q.v + 1)\n}}"));
    passes("type R = {v: num?, w: num?}\nlet q: R = {v: 1, w: 1}\nlet r = q\nif q.v != missing {\n r.w = missing\n print(q.v + 1)\n}");
}

#[test]
fn a_call_that_writes_the_field_ends_a_proof() {
    let wipe = format!("{Q}fn wipe(r: R) {{ r.v = missing }}\n");
    ends(&format!("{wipe}if q.v != missing {{\n wipe(q)\n print(q.v + 1)\n}}"));
    ends(&format!("{wipe}if q.v != missing {{\n q.wipe()\n print(q.v + 1)\n}}"));
    ends(&format!("{wipe}if q.v == missing {{ fail(\"none\") }}\nwipe(q)\nprint(q.v + 1)"));
    ends(&format!("{wipe}fn yes(r: R) -> bool {{ wipe(r)\n return true }}\nif q.v != missing and yes(q) {{ print(q.v + 1) }}"));
    ends(&format!("{Q}fn go(f: fn() -> nil) {{\n if q.v != missing {{\n  f()\n  print(q.v + 1)\n }}\n}}"));
    let (_, hint) = only(&format!("{wipe}if q.v != missing {{\n wipe(q)\n print(q.v + 1)\n}}"));
    assert_eq!(hint, "wipe on line 5 can change q.v, so take its value first, let v = q.v");
}

#[test]
fn a_loop_reads_the_write_at_its_end() {
    let wipe = format!("{Q}fn wipe(r: R) {{ r.v = missing }}\n");
    ends(&format!("{wipe}if q.v != missing {{\n for i in [1, 2] {{\n  print(q.v + 1)\n  wipe(q)\n }}\n}}"));
    ends(&format!("{wipe}while q.v != missing {{\n wipe(q)\n print(q.v + 1)\n}}"));
    ends(&format!("{Q}fn gen() -> Stream[num] {{ yield 1\n q.v = missing\n yield 2 }}\nlet s = gen()\nif q.v != missing {{\n for i in s {{ print(q.v + 1) }}\n}}"));
}

#[test]
fn both_branches_take_what_they_ended() {
    let two = "type R = {v: num?, w: num?}\nlet q: R = {v: 1, w: 1}\nlet r = q\nlet b = len(\"ab\") > 1\n";
    let body = "if b { r.v = missing } else { r.w = missing }";
    ends(&format!("{two}if q.v != missing and q.w != missing {{\n {body}\n print(q.v + 1)\n}}"));
    ends(&format!("{two}if q.v != missing and q.w != missing {{\n {body}\n print(q.w + 1)\n}}"));
}

#[test]
fn a_function_that_outlives_the_proof_does_not_have_it() {
    ends("let x: num? = 1\nlet f = fn() => 0\nif x != missing { f = fn() => x + 1 }\nx = missing\nprint(f())");
    passes("let x: num? = 1\nif x != missing { print([1, 2].map(fn(n) => n + x)) }");
}

#[test]
fn whoever_keeps_a_narrowed_record_holds_it_as_declared() {
    assert_eq!(errors(&format!("{Q}fn tell(r: {{v: num}}) {{ print(r.v) }}\nif q.v != missing {{ tell(q) }}")), [
        "argument wants {v: num}, and q is R to whoever holds it next"
    ]);
    passes(&format!("{Q}fn tell(r: {{v: num}}) {{ print(r.v) }}\nif q.v != missing {{ tell({{...q}}) }}"));
    assert_eq!(errors(&format!("{Q}if q.v != missing {{\n let keep = [q]\n q.v = missing\n print(keep[0].v + 1)\n}}")), [
        "cannot + num? and num"
    ]);
    passes("type R = {v: num?}\nlet q: R? = {v: 1}\nfn tell(r: R) { print(r.v) }\nif q != missing { tell(q) }");
    passes(&format!("{Q}fn tell(r: R) {{ print(r.v) }}\nif q.v != missing {{\n q.tell()\n tell(q)\n}}"));
}

#[test]
fn a_call_that_writes_nothing_keeps_a_proof() {
    let u = "type U = {email: str?, seen: num}\nlet u: U = {email: \"a\", seen: 0}\nfn send(to: str) { print(to) }\n";
    passes(&format!("{u}if u.email != missing {{\n print(\"x\")\n send(u.email)\n send(u.email)\n}}"));
    passes(&format!("{u}fn mark(u: U) {{ u.seen = u.seen + 1 }}\nif u.email != missing {{\n mark(u)\n send(u.email)\n}}"));
    passes(&format!("{u}fn each(xs: num[], f: fn(num) -> nil) {{ for x in xs {{ f(x) }} }}\nif u.email != missing {{\n each([1], fn(n) {{ print(n) }})\n send(u.email)\n}}"));
    passes(&format!("{u}service Mail {{ fn go(to: str) -> nil }}\nlayer Out: Mail {{ fn go(to) {{ print(to) }} }}\nprovide Out {{\n if u.email != missing {{\n  Mail.go(u.email)\n  Mail.go(u.email)\n }}\n}}"));
    passes(&format!("{u}if u.email != missing {{\n read(\"f\")\n send(u.email)\n}}"));
}

#[test]
fn a_layer_in_sight_that_writes_the_field_ends_a_proof() {
    ends(&format!("{Q}service S {{ fn go(r: R) -> nil }}\nlayer L: S {{ fn go(r) {{ r.v = missing }} }}\nprovide L {{\n if q.v != missing {{\n  S.go(q)\n  print(q.v + 1)\n }}\n}}"));
}

#[test]
fn a_spread_has_the_fields_its_type_lists() {
    let t = "type A = {a: num}\ntype B = {b: num}\nlet a: A = {a: 1}\nlet b: B = {b: 2, a: \"x\"}\n";
    passes(&format!("{t}let q = {{...a, ...b}}\nprint(q.a + q.b)"));
    passes(&format!("{t}let q = {{a: 5, ...b}}\nprint(q.a + 1)"));
    assert_eq!(errors("fn f[R](r: R) -> R {\n let q = {...r}\n return r\n}"), ["can only spread a record, got R"]);
}

#[test]
fn a_constrained_value_does_not_change_in_place() {
    let p = "type P = {xs: num[] where len(it) <= 2}\nlet p = {xs: [1, 2]} as P\n";
    let (message, hint) = only(&format!("{p}p.xs.push(3)"));
    assert_eq!(message, "push would change p.xs in place, and nothing would check num[] where len(it) <= 2 again");
    assert_eq!(hint, "build the new value and convert it, as num[] where len(it) <= 2");
    for bad in [
        "let a = p.xs\na.push(3)",
        "let a: num[] = p.xs",
        "let a: num[] = []\na = p.xs",
        "let r = {xs: [1]}\nr.xs = p.xs",
    ] {
        assert_eq!(errors(&format!("{p}{bad}")).len(), 1, "{bad}");
    }
    let first = "type F = {xs: num[] where it[0] > 0}\nlet f = {xs: [1, 2]} as F\n";
    assert_eq!(errors(&format!("{first}f.xs[0] = 0")).len(), 1);
    passes(&format!("{p}p.xs[0] = 5"));
    passes(&format!("{p}fn total(xs: num[]) -> num => xs.sum()\nprint(total(p.xs), p.xs.map(fn(x) => x + 1), p.xs[0])\np.xs = [1] as num[] where len(it) <= 2"));
}

#[test]
fn a_layer_names_its_parameters_as_the_operation_does() {
    let s = "service S { fn f(x: num, y: num) -> num }\n";
    let (message, hint) = only(&format!("{s}layer L: S {{ fn f(y: num, x: num) => x - y }}"));
    assert_eq!(message, "L's f calls its parameters y, x, and S calls them x, y");
    assert_eq!(hint, "fn f(x, y)");
    passes(&format!("{s}layer L: S {{ fn f(x: num, y: num) => x - y }}"));
    passes(&format!("{s}layer L: S {{ fn f(x, _) => x }}"));
    assert_eq!(errors(&format!("{s}layer L: S {{ fn f(a, b) => a - b }}")).len(), 1);
    // With one parameter of its type there is nothing to take it for.
    passes("service S { fn f(time: dur, n: num) -> num }\nlayer L: S { fn f(wait, n) => n }");
}

#[test]
fn a_match_on_many_literals_takes_time_in_step_with_its_arms() {
    let mut source = String::from("fn f(x: num) -> num => match x {\n");
    for i in 0..40_000 {
        let _ = writeln!(source, "{i} => 1");
    }
    source.push_str("_ => 0\n}");
    let start = Instant::now();
    passes(&source);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    assert_eq!(errors("fn f(x: num) -> num => match x {\n1 => 1\n2 or 1 => 2\n1 => 3\n_ => 0\n}"), [
        "this arm is unreachable, earlier arms cover it"
    ]);
    assert_eq!(errors("fn f(x: num) -> num => match x {\n0 => 1\n1 => 2\n}"), ["match does not cover 2"]);
}

const SPAN: &str = "type Span = {lo: num, hi: num where it > lo}\nlet s = {lo: 1, hi: 5} as Span\n";

#[test]
fn a_field_another_is_judged_by_does_not_change_by_itself() {
    let (message, hint) = only(&format!("{SPAN}s.lo = 9"));
    assert_eq!(message, "s.lo cannot change by itself, because hi is num where it > lo");
    assert_eq!(hint, "s = {...s, lo: 9} as Span");
    passes(&format!("{SPAN}{hint}"));
    let outer = "type O = {n: num, s: {lo: num, hi: num where it > lo}}\nlet o = {n: 1, s: {lo: 1, hi: 5}} as O\n";
    let (_, hint) = only(&format!("{outer}o.s.lo = 9"));
    passes(&format!("{outer}{hint}"));
    passes(&format!("{outer}o.n = 2"));
    for bad in ["s.hi = 0", "s.hi = s.hi", "s[\"lo\"] = 9"] {
        assert_eq!(errors(&format!("{SPAN}{bad}")).len(), 1, "{bad}");
    }
    let deep = "type O = {w: {n: num}, xs: num[], hi: num where it > w.n and it > len(xs)}\nlet o = {w: {n: 1}, xs: [1], hi: 5} as O\n";
    for bad in ["o.w.n = 9", "o.w = {n: 9}", "o.xs.push(3)", "let w = o.w", "let xs = o.xs"] {
        assert_eq!(errors(&format!("{deep}{bad}")).len(), 1, "{bad}");
    }
    passes(&format!("{deep}o.xs[0] = 9\nlet w = {{...o.w}}\nw.n = 9\nlet xs = o.xs[:]\nxs.push(1)\nprint(o.w.n, o.xs.sum())"));
    let own = "type O = {n: num, xs: num[] where it[0] > n}\nlet o = {n: 1, xs: [5]} as O\n";
    for bad in ["o.xs[0] = 0", "o.xs.push(3)", "o.n = 9", "let xs = o.xs"] {
        assert_eq!(errors(&format!("{own}{bad}")).len(), 1, "{bad}");
    }
    let rows = "type Span = {lo: num, hi: num where it > lo}\nlet xs = [{lo: 1, hi: 5} as Span]\nlet t = Table(xs)\n";
    for bad in ["xs[0].lo = 9", "t[0].lo = 9", "t.lo = [9]", "t.lo[0] = 9"] {
        assert_eq!(errors(&format!("{rows}{bad}")).len(), 1, "{bad}");
    }
}

#[test]
fn a_second_name_does_not_forget_a_rule_between_fields() {
    let (message, hint) = only(&format!("{SPAN}let r: {{lo: num}} = s"));
    assert_eq!(message, "r and s would be one value, and a change to r would skip hi, num where it > lo");
    assert_eq!(hint, "give r the type Span, or copy it, {...s}");
    passes(&format!("{SPAN}let r: {{lo: num}} = {{...s}}\nr.lo = 9"));
    passes(&format!("{SPAN}let r = s\nlet q: Span = s\nfn low(r: {{lo: num}}) -> num => r.lo\nprint(low(s))"));
}

#[test]
fn a_rule_between_fields_goes_no_further_than_its_record() {
    let f = format!("{SPAN}fn f(s: Span) {{ print(s) }}\n");
    for bad in [
        "f({...s, lo: 9})",
        "let q = {...s, lo: 9}\nf(q)",
        "f({lo: 9, hi: s.hi})",
        "let {hi} = s\nf({lo: 9, hi: hi})",
        "f({lo: 9, hi: 5})",
        "let x = 9\nf({lo: x, hi: 5})",
        "f({...{lo: 9}, hi: 5})",
    ] {
        assert_eq!(errors(&format!("{f}{bad}")).len(), 1, "{bad}");
    }
    passes(&format!("{f}f({{lo: 1, hi: 5}})\nf({{...s}})\nf({{...s, lo: 2}} as Span)\nlet a: num = s.hi"));
    let (_, hint) = only(&format!("{f}let x = 9\nf({{lo: x, hi: 5}})"));
    assert_eq!(hint, "{lo: x, hi: 5} as Span");
}

#[test]
fn a_proof_in_a_package_ends_where_a_layer_elsewhere_may_answer() {
    let shop = |body: &str| {
        let text = format!("type R = {{v: num?}}\nservice S {{ fn go(r: R) -> nil }}\nfn f(q: R) -> num {{\n if q.v == missing {{ return 0 }}\n {body}\n}}");
        let out = check_with(Loader::new([("shop", text.as_str())]), None, "use \"shop\"\nprint(1)").0;
        out.diags.into_iter().map(|d| d.message).collect::<Vec<_>>()
    };
    for body in ["S.go(q)\n return q.v + 1", "read(\"a\")\n return q.v + 1", "g(q)\n return q.v + 1\n}\nfn g(q: R) {\n S.go(q)"] {
        assert!(shop(body).concat().contains("cannot + num? and num"), "{body}\n{:?}", shop(body));
    }
    assert!(shop("let v = q.v\n S.go(q)\n return v + 1").is_empty());
    assert!(shop("print(q)\n return q.v + 1").is_empty());
    // A layer in sight, laid by the package itself, is known.
    let own = "return provide Quiet { S.go(q)\n q.v + 1 }\n}\nlayer Quiet: S {\n fn go(r: R) { }";
    assert_eq!(shop(own), Vec::<String>::new());
    // The file that has the layer knows what it writes.
    let user = "use \"shop\"\nlayer L: shop.S { fn go(r: shop.R) { } }\nlet q: shop.R = {v: 1}\nprovide L { if q.v != missing {\n shop.f(q)\n print(q.v + 1) } }";
    let text = "type R = {v: num?}\nservice S { fn go(r: R) -> nil }\nfn f(q: R) { S.go(q) }";
    let out = check_with(Loader::new([("shop", text)]), None, user).0;
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let out = check_with(Loader::new([("shop", text)]), None, &user.replace("{ } }", "{ r.v = missing } }")).0;
    assert_eq!(out.diags.len(), 1, "{:?}", out.diags);
}

#[test]
fn a_session_may_declare_a_layer_later() {
    let first = "type R = {v: num?}\nservice S { fn go(r: R) -> nil }\nfn f(q: R) -> num {\n if q.v == missing { return 0 }\n S.go(q)\n return q.v + 1\n}";
    let tree = monty_derive::parse(first).expect("it parses");
    assert_eq!(monty_check::Checker::session(None, common::loader()).check(&tree).diags.len(), 1);
    assert_eq!(monty_check::Checker::new(None, common::loader()).check(&tree).diags.len(), 0);
}
