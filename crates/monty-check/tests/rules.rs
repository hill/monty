//! Rules about types that hold themselves, about what an assignment does to
//! what was known, and about a module that cannot be loaded.

mod common;

use common::{check, check_with, errors};
use monty_check::Loader;

/// The one mistake in a program, and what to try.
fn only(source: &str) -> (String, String) {
    let (out, _) = check(source);
    assert_eq!(out.diags.len(), 1, "{source}\n{:?}", out.diags);
    (out.diags[0].message.clone(), out.diags[0].hint.clone().unwrap_or_default())
}

fn passes(source: &str) {
    assert_eq!(errors(source), Vec::<String>::new(), "{source}");
}

#[test]
fn a_type_that_can_never_be_finished_is_refused() {
    for (source, message, hint) in [
        ("type A = {x: A}", "A always holds another A, so no value of it could be finished", "x: A?"),
        ("type A = {b: B}\ntype B = {a: A}", "A always holds another A, so no value of it could be finished", "b: B?"),
        ("type A = (num, A)", "A always holds another A, so no value of it could be finished", "A? or A[] can end"),
        ("type A = A?", "A is only another name for itself", "type A = {next: A?}"),
        ("type A[T] = {x: A[T[]]?}", "A holds A at a type that grows each time round", "A[T]"),
    ] {
        assert_eq!(only(source), (message.into(), hint.into()), "{source}");
    }
    passes("type A = {b: B?}\ntype B = {a: A[]}\nlet a: A = {b: {a: [{b: missing}]}}");
}

#[test]
fn a_type_that_holds_itself_goes_by_its_name() {
    let (out, checker) = check("type P = {name: str, boss: P?}\nlet p: P = {name: \"a\", boss: missing}\nlet q = p.boss");
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let shown = |n: &str| checker.pretty(&checker.type_of(n).expect("a declared name"));
    assert_eq!((shown("p").as_str(), shown("q").as_str()), ("P", "P?"));
    let short = "type P = {name: str, boss: P?}\nlet p: P = {name: \"a\", boss: {name: \"b\"}}";
    assert_eq!(errors(short), ["let p wants P, got {name: str, boss: {name: str}}"]);
}

#[test]
fn two_types_that_unfold_alike_are_alike() {
    let types = "type A = {v: num, next: A?}\ntype B = {v: num, next: B?}\ntype C = {v: str, next: C?}\n";
    passes(&format!("{types}fn f(a: A) -> B => a"));
    assert_eq!(errors(&format!("{types}fn f(a: A) -> C => a")).len(), 1);
}

#[test]
fn a_match_on_a_tree_ends() {
    let tree = "type T = {v: num, l: T?, r: T?}\n";
    passes(&format!("{tree}fn size(t: T?) -> num => match t {{ missing => 0, {{l, r}} => 1 + size(l) + size(r) }}"));
    let gap = format!("{tree}fn f(t: T) -> num => match t {{ {{l: missing}} => 0, {{l: {{l: missing}}}} => 1 }}");
    assert_eq!(errors(&gap), ["match does not cover {l: {l: a present value, r: missing}, r: missing}"]);
}

#[test]
fn one_constraint_equals_another_that_reads_the_same() {
    let inner = "fn inner(n: num where it >= 1) -> num => n\n";
    passes(&format!("{inner}fn outer(n: num where it >= 1) -> num => inner(n)"));
    let wider = format!("{inner}fn outer(n: num where it >= 0) -> num => inner(n)");
    assert_eq!(errors(&wider), ["argument wants num where it >= 1, got num where it >= 0"]);
}

#[test]
fn an_assignment_ends_what_a_test_proved() {
    let start = "let x: num? = 3\n";
    let after = "cannot + num? and num";
    for body in [
        "if x != missing { x = missing\nprint(x + 1) }",
        "x = 4\nfor i in range(3) { print(x + 1)\nx = missing }",
        "if x != missing { x = missing } else { fail(\"no\") }\nprint(x + 1)",
        "while x != missing { if x > 3 { break }\nx = x + 1 }\nprint(x + 1)",
    ] {
        assert_eq!(errors(&format!("{start}{body}")), [after], "{body}");
    }
    assert_eq!(errors(&format!("{start}x = \"a\"")), ["x wants num?, got str"]);
}

#[test]
fn a_module_that_does_not_check_is_reported_once() {
    let loader = Loader::new([("shop", "type Order = {id: num}\nfn total() -> num => \"a\"")]);
    let source = "use \"shop\"\nlet o: shop.Order = {id: 1}\nlet all: shop.Order[] = [o]\nprint(shop.total(), shop.rate)";
    let (out, _) = check_with(loader, None, source);
    let said: Vec<_> = out.diags.iter().map(|d| (d.line, d.message.as_str())).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].1.starts_with("shop does not check: "), "{said:?}");
}

#[test]
fn a_default_is_filled_only_where_every_field_is_known() {
    let line = "type Line = {sku: str, count: num = 1}\n";
    passes(&format!("{line}let l: Line = {{sku: \"a\"}}"));
    let typo = format!("{line}let l: Line = {{sku: \"a\", cuont: 2}}");
    assert_eq!(errors(&typo), ["let l wants Line, got {sku: str, cuont: num}"]);
    assert_eq!(errors("let m: Map[str, num] = {a: \"x\"}"), ["let m wants Map[str, num], got {a: str}"]);
}

#[test]
fn a_name_inferred_too_wide_says_what_to_write() {
    let types = "type V = {state: str in [\"a\", \"b\"]}\nfn f(v: V) -> num => 1\n";
    passes(&format!("{types}f({{state: \"a\"}})"));
    let (message, hint) = only(&format!("{types}let j = {{state: \"a\"}}\nf(j)"));
    assert_eq!((message.as_str(), hint.as_str()), ("argument wants V, got {state: str}", "let j: V = ..."));
}

#[test]
fn a_default_outside_a_constraint_leaves_the_base() {
    let v = "let v: (num where it >= 0)? = missing\n";
    passes(&format!("{v}let n: num = v ?? -1"));
    assert_eq!(errors(&format!("{v}let n: num where it >= 0 = v ?? -1")).len(), 1);
    assert_eq!(errors(&format!("{v}let n = v ?? \"a\"")), ["?? wants a default of type num where it >= 0, got str"]);
}

#[test]
fn only_a_number_stands_for_a_distribution_of_numbers() {
    passes("fn f(d: Dist[num]) -> num => mean(d)\nf(3)");
    assert_eq!(errors("fn f(d: Dist[bool]) -> num => p(d)\nf(3)"), ["argument wants Dist[bool], got num"]);
    assert_eq!(errors("choice([\"a\"]).median()"), ["median wants Dist[num], got Dist[str]"]);
}

#[test]
fn a_mask_rules_out_what_is_missing() {
    let t = "type R = {a: num?, b: num?}\nlet t: Table[R] = Table([{a: 1, b: missing}, {a: missing, b: 2}])\nlet u = t\n";
    for sound in [
        "t[t.a != missing].a.mean()",
        "t[missing != t.a and t.b != missing].b.mean()",
        "t[t.a != missing][0].a + 1",
        "t.filter(fn(r) => r.a != missing).a.mean()",
        "t.a[t.a != missing].mean()",
        "t.a.list().filter(fn(x) => x != missing).sum()",
        "let w: Table[R] = t[t.a != missing]",
        "fn f(t: Table[R]) => len(t)\nf(t[t.a != missing])",
        "let xs: num?[] = t.a.list().filter(fn(x) => x != missing)",
    ] {
        passes(&format!("{t}{sound}"));
    }
    for unsound in [
        "t[t.a != missing].b.mean()",
        "t[u.a != missing].a.mean()",
        "t[t.a != missing or t.b != missing].a.mean()",
        "t[t.a == missing].a.mean()",
        "t[not (t.a != missing)].a.mean()",
    ] {
        assert_eq!(errors(&format!("{t}{unsound}")), ["mean wants Column[num], got Column[num?]"], "{unsound}");
    }
    let shared = "let rows: {a: num?}[] = [{a: 1}]\nlet kept = rows.filter(fn(r) => r.a != missing)\nkept[0].a + 1";
    assert_eq!(errors(shared), ["cannot + num? and num"]);
    let (_, hint) = only(&format!("{t}fn f(t: Table[R]) => len(t)\nlet w = t[t.a != missing]\nf(w)"));
    assert_eq!(hint, "let w: Table[R] = ...");
}

#[test]
fn a_gap_in_a_list_makes_its_values_optional() {
    passes("let a: num?[] = [1, missing]\nlet b: num?[] = [missing, 1]\nlet c: Column[num?] = Column([1, missing])");
    assert_eq!(errors("let a: num[] = [1, missing]"), ["let a wants num[], got num?[]"]);
}

#[test]
fn a_zero_among_the_rows_settles_no_unit() {
    let t = "type Step = {t: num[s], x: num[m]}\n";
    for sound in [
        "let a: Step[] = [{t: 0, x: 0}, {t: 2, x: 6}]",
        "let a: Step[] = [{t: 2, x: 6}, {t: 0, x: 0}]",
        "let a: Table[Step] = Table([{t: 0, x: 0}, {t: 2, x: 6}])",
    ] {
        passes(&format!("{t}{sound}"));
    }
    for unsound in [
        "let a: Step[] = [{t: 0, x: 0}, {t: \"b\", x: 6}]",
        "let n = 2\nlet a: Step[] = [{t: 0, x: 0}, {t: n, x: 6}]",
        "fn f(a: Step[]) => len(a)\nf([{t: 0, x: 0}, {t: 2, x: 6}])",
        "fn f(a: Table[Step]) => len(a)\nf(Table([{t: 0, x: 0}, {t: 2, x: 6}]))",
    ] {
        assert!(!errors(&format!("{t}{unsound}")).is_empty(), "{unsound}");
    }
}

#[test]
fn a_numeric_parameter_takes_a_number_or_what_holds_them() {
    let f = "native fn f[X: numeric](x: X) -> X\nnative fn g[X: numeric](x: X, y: X) -> X\n";
    let run = |body: &str| {
        let loader = Loader::new([("lib", f)]);
        let (out, _) = check_with(loader, None, &format!("use \"lib\"\n{body}"));
        out.diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
    };
    for sound in [
        "let a: num = lib.f(1)",
        "let a: Dist[num] = lib.f(1 to 2)",
        "let a: Column[num] = lib.f(Column([1]))",
        "let a: Column[num] = lib.g(2, Column([1]))",
        "let a: Dist[num] = lib.g(1 to 2, 3)",
        "let a: num[] = [1].map(lib.f)",
        "fn h(x: num where it > 0) -> num => lib.f(x)",
    ] {
        assert_eq!(run(sound), Vec::<String>::new(), "{sound}");
    }
    for (bad, said) in [
        ("lib.f(\"a\")", "argument wants num, got str"),
        ("lib.f([1])", "argument wants num, got num[]"),
        ("lib.f(3 as num[m])", "argument wants num, got num[m]"),
        ("lib.f(Column([1, missing]))", "argument wants num, got Column[num?]"),
        ("lib.g(Column([1]), 1 to 2)", "argument wants Column[num], got Dist[num]"),
        ("[\"a\"].map(lib.f)", "map wants fn(str) -> ?, got fn(x: num) -> num"),
    ] {
        assert_eq!(run(bad), [said], "{bad}");
    }
}

#[test]
fn a_function_of_numbers_says_so() {
    let mean = "fn mean[X: nums](xs: X) -> num => 1\n";
    passes(&format!("{mean}mean([1, 2])\nmean(Column([1]))\nmean([])\nfn f[Y: nums](y: Y) -> num => mean(y)"));
    passes(&format!("{mean}let far: num[m][] = [1, 2]\nmean(far)"));
    assert_eq!(errors(&format!("{mean}mean([\"a\"])")), ["xs wants num[] or Column[num], got str[]"]);
    assert_eq!(errors(&format!("{mean}fn f[Y](y: Y) -> num => mean(y)")), ["xs wants num[] or Column[num], got Y"]);
}

#[test]
fn neighbouring_functions_call_each_other() {
    let even = "fn even(n: num) -> bool => if n == 0 { true } else { odd(n - 1) }\n";
    let odd = "fn odd(n: num) -> bool => if n == 0 { false } else { even(n - 1) }\n";
    passes(&format!("fn f() -> bool {{\n{even}{odd}return even(4)\n}}"));
    // Something runs in between, and could call the first too early.
    let (message, hint) = only(&format!("fn f() -> bool {{\n{even}let x = even(2)\n{odd}return x\n}}"));
    assert_eq!((message.as_str(), hint.as_str()), ("unknown name 'odd'", "odd is declared further down, on line 4"));
}

#[test]
fn a_guess_at_a_name_is_answered_with_the_right_one() {
    for (source, message, hint) in [
        ("let xs = [1]\nxs.len()", "num[] has no method 'len'", "len(xs)"),
        ("let s = \"a\"\ns.length()", "str has no method 'length'", "len(s)"),
        ("[1].count()", "count wants (match: fn(T) -> bool)", "len(xs)"),
        ("use \"math\"\nmath.floor(2.5)", "math has no 'floor'", "floor(x)"),
        ("use \"math\"\nmath.max(1, 2)", "math has no 'max'", "max(a, b)"),
        ("fn f(n: num where n >= 1) -> num => n", "unknown name 'n'", "where it >= 1, since it names the value"),
    ] {
        assert_eq!(only(source), (message.into(), hint.into()), "{source}");
    }
}

#[test]
fn a_type_written_almost_right_shows_the_right_one() {
    for (source, hint) in [
        ("type V = \"a\" | \"b\"", "\"a\" or \"b\""),
        ("type V = 1 | 2", "1 or 2"),
        ("let x: num? where it >= 0 = 3", "(num where ...)?"),
    ] {
        let e = monty_derive::parse(source).expect_err(source);
        assert!(format!("{e:?}").contains(&format!("{hint:?}")), "{source}\n{e:?}");
    }
}
