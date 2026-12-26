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

#[test]
fn a_value_short_of_a_claim_is_told_how_to_make_it() {
    let hint = |source: &str| check(source).0.diags.first().and_then(|d| d.hint.clone());
    let to = |hint_text: &str| Some(hint_text.to_string());
    let take = "type P = {x: num[m] where it > 0}\nfn f(p: P) -> num { return 1 }\nfn g(a: num[m]) -> num { return 1 }\n";
    assert_eq!(hint(&format!("{take}g(3)")), to("3 as num[m]"));
    assert_eq!(hint(&format!("{take}g(1 + 2)")), to("(1 + 2) as num[m]"));
    assert_eq!(hint(&format!("{take}f({{x: 3}})")), to("{x: 3} as P"));
    // The wrong unit, and a number that is plainly no good, are mistakes.
    assert_eq!(hint(&format!("{take}let s: num[s] = 3\ng(s)")), None);
    assert_eq!(hint(&format!("{take}f({{x: -3}})")), None);
}

#[test]
fn a_hint_about_a_type_that_holds_itself_ends() {
    let tree = "type Tree = {v: num, kids: Tree[]}\nfn f(t: Tree) -> num { return 1 }\n";
    let said = errors(&format!("{tree}let t = {{v: \"a\", kids: []}}\nf(t)"));
    assert_eq!(said.len(), 1, "{said:?}");
}
