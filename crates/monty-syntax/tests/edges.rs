//! Where one statement ends and the next begins, and how deep one may go.

use monty_syntax::ast::*;
use monty_syntax::{format_source, parse};

fn statements(src: &str) -> usize {
    parse(src).unwrap_or_else(|e| panic!("{src}\n{e}")).len()
}

fn unchanged(src: &str) {
    assert_eq!(format_source(src).unwrap_or_else(|e| panic!("{src}\n{e}")), src);
}

fn becomes(src: &str, want: &str) {
    assert_eq!(format_source(src).unwrap_or_else(|e| panic!("{src}\n{e}")), want);
    unchanged(want);
}

#[test]
fn a_bracket_on_a_fresh_line_starts_a_statement() {
    for src in [
        "let n = p.x\n(1, 2)",
        "let n = p?.x\n(1, 2)",
        "let n = p as Row\n[1].len()",
        "let n = p as Row\n[].len()",
        "let n = p as Row\n?",
        "type A = Row\n[1, 2]",
        "x |> len\n(1, 2)",
        "before\n{a: 1}",
    ] {
        assert_eq!(statements(src), 2, "{src}");
    }
    assert_eq!(statements("p.x(\n1\n)"), 1);
    assert_eq!(statements("before {\n}"), 1);
}

#[test]
fn a_suffix_follows_a_string_that_spans_lines() {
    for src in ["let c = \"a\nb\"[0]\n", "let c = \"a\nb\" to 3\n", "let c = \"${f(\n1)}\"[0]"] {
        assert_eq!(statements(src), 1, "{src}");
    }
    unchanged("let c = \"a\nb\"[0]\n");
}

#[test]
fn an_arm_gives_a_record_with_a_keyword_for_a_field() {
    unchanged("let r = match x {\n  _ => {type: 1}\n}\n");
    let arm = |src: &str| match parse(src).unwrap().remove(0).kind {
        StmtKind::Expr(Expr { kind: ExprKind::Match(_, mut arms), .. }) => arms.remove(0).body,
        other => panic!("{other:?}"),
    };
    for body in ["if a { b }", "let a = 1", "return 1", "for a in b { c }", "match a { b => c }", "not a"] {
        assert!(matches!(arm(&format!("match x {{ _ => {{ {body} }} }}")), ArmBody::Block(_)), "{body}");
    }
}

#[test]
fn a_soft_word_is_a_name_before_an_operator() {
    for word in ["provide", "service", "layer"] {
        for op in ["to", "near"] {
            unchanged(&format!("let {word} = 1\nlet x = {word} {op} 2\n"));
        }
        unchanged(&format!("{word} near 2 within 1\n"));
        unchanged(&format!("type A = num where {word} near 3 within {word}\n"));
    }
    unchanged("fn f() -> num where provide needs {} {\n}\n");
    unchanged("let r = provide Fixed {\n  a\n}\n");
}

#[test]
fn a_dot_after_a_number_is_part_of_it() {
    for (src, hint) in [("let x = 5.round()", "(5).round"), ("1.5.abs()", "(1.5).abs"), ("5.type", "(5).type")] {
        assert_eq!(parse(src).unwrap_err().hint.as_deref(), Some(hint));
    }
    for src in ["(5).round()", "5.", "5. + 1", "5.e3", "5.s", "xs[1:5].f()"] {
        assert_eq!(statements(src), 1, "{src}");
    }
}

#[test]
fn an_interpolation_keeps_its_own_lines() {
    assert_eq!(statements("\"${match x {\n  [a] => b\n  [c] => d\n}}\""), 1);
    assert_eq!(parse("\"${\n\na b}\"").unwrap_err().line, 3);
    assert_eq!(parse("\n\"${\n5.f}\"").unwrap_err().line, 3);
    let StmtKind::Expr(e) = parse("\n\"${\"${a}\"}\"").unwrap().remove(0).kind else { panic!() };
    let ExprKind::FString(outer) = e.kind else { panic!() };
    let FPart::Expr(Expr { kind: ExprKind::FString(inner), .. }) = &outer[0] else { panic!() };
    let FPart::Expr(a) = &inner[0] else { panic!() };
    assert_eq!((a.pos.line, a.pos.col), (2, 7));
}

#[test]
fn a_string_in_an_interpolation_holds_any_brace() {
    for src in [
        "let a = \"${f(\"${g(\"}\")}\")}\"\n",
        "let a = \"${f(\"${g(\"{\")}\")}\"\n",
        "let a = \"${\"${\"${\"{\"}\"}\"}\"\n",
    ] {
        unchanged(src);
    }
}

#[test]
fn a_value_that_starts_with_a_sign_keeps_its_brackets() {
    unchanged("let f = fn(a) {\n  g()\n  (-a)\n}\n");
    unchanged("let a = 1\n(~a).f()\n");
    becomes("let b = (-a)\n", "let b = -a\n");
}

#[test]
fn brackets_that_carry_meaning_stay() {
    for src in [
        "(a,)\n",
        "(r.f)(x)\n",
        "(x |> f)(1)\n",
        "(x |> f).g\n",
        "(?).x\n",
        "let a: (num?)? = b\n",
        "(a ** -(b as num)) or c\n",
        "let a = 1e999\n",
        "match x {\n  1e999 => a\n}\n",
    ] {
        let once = format_source(src).unwrap();
        assert_eq!(format!("{:?}", kinds(&once)), format!("{:?}", kinds(src)), "{src}{once}");
    }
}

/// The shape of a one-statement program, by the brackets a reader would draw.
fn kinds(src: &str) -> String {
    let text = format!("{:?}", parse(src).unwrap_or_else(|e| panic!("{src}\n{e}")));
    text.split("Pos {").map(|part| part.split_once('}').map_or(part, |(_, rest)| rest)).collect::<String>()
        .split("id: ").map(|part| part.trim_start_matches(|c: char| c.is_ascii_digit())).collect()
}

#[test]
fn a_remark_stays_inside_the_brackets_it_was_written_in() {
    for src in [
        "type A = {\n  # first\n  a: num,  # beside\n  b: num,\n  # last\n}\n",
        "if a {\n  b()\n  # end of the first\n} else if c {  # why\n  # only this\n} else {\n  d()\n  # end of the last\n}\n",
        "let l = [\n  # one\n  1,  # uno\n  # two\n  2,\n  # done\n]\n",
        "f(\n  a,  # one\n  # two\n  b: 2,\n)\n",
        "let r = {\n  # one\n  a: 1,\n}\n",
        "let m = match a {\n  # one\n  1 => 2  # beside\n  # two\n  _ => {\n    f()\n    # in the arm\n  }\n  # done\n}\n",
        "let x = xs\n  # keep\n  |> filter(f)  # beside\n  |> len\n",
        "let f = fn() {\n  # why\n  g()\n}\n",
        "foreign \"c\" {\n  # one\n  fn a()  # beside\n  # done\n}\n",
        "if a {\n} else {\n  # why\n  if b {\n  }\n}\n",
    ] {
        unchanged(src);
    }
}

#[test]
fn a_remark_that_moves_stays_a_remark() {
    becomes("f(a, ## note\nb)\ng()\n", "f(a, b)  ## note\ng()\n");
    becomes("f(a,\nb, ## note\nc)\ng()\n", "f(a, b, c)\n# ## note\ng()\n");
    becomes("f(a,\nb, # %%\nc)\ng()\n", "f(a, b, c)\n# # %%\ng()\n");
    becomes("let a = \"${b # why\n}\"\n", "let a = \"${b}\"  # why\n");
}

/// Runs on a stack that holds the deepest tree the parser allows.
fn roomy(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(work).unwrap().join().unwrap();
}

#[test]
fn nesting_without_end_is_an_error() {
    roomy(|| {
        let deep = |open: &str, close: &str, n: usize| format!("{}1{}", open.repeat(n), close.repeat(n));
        for (open, close) in [
            ("(", ")"), ("[", "]"), ("- ", ""), ("not ", ""), ("1 ** ", ""), ("a ?? ", ""), ("fn() => ", ""),
            ("f(", ")"), ("a[", "]"), ("{a: ", "}"), ("match a { b => ", "}"), ("if a { ", "} else { b }"),
            ("if a { b } else ", ""), ("while a { ", "}"), ("\"${", "}\""), ("provide A { ", "}"),
        ] {
            let e = parse(&deep(open, close, 100_000)).expect_err(open);
            assert!(e.message.contains("nests more than"), "{open}: {e}");
            if !open.starts_with("if a { b }") {
                let near = deep(open, close, 200);
                format_source(&near).unwrap_or_else(|e| panic!("{open}: {e}"));
            }
        }
        for src in [
            format!("type A = num{}", "[]".repeat(100_000)),
            format!("type A = {}num{}", "(".repeat(100_000), ")".repeat(100_000)),
            format!("let {}a{} = b", "[".repeat(100_000), "]".repeat(100_000)),
            format!("if a {{}}{}", " else if a {}".repeat(100_000)),
        ] {
            assert!(parse(&src).unwrap_err().message.contains("nests more than"));
        }
        for link in ["+ 1", ".b", "|> f", "or a", "< 2", "& 3"] {
            assert!(parse(&format!("a{}", format!(" {link}").repeat(100_000))).is_err(), "{link}");
        }
    });
}

#[test]
fn formatting_nested_functions_takes_no_longer_with_each_level() {
    roomy(|| {
        for open in ["fn() { ", "match a { _ => fn() { "] {
            let close = "}".repeat(open.matches('{').count());
            let src = format!("let a = {}1{}\n", open.repeat(100), close.repeat(100));
            format_source(&src).unwrap();
        }
    });
}

#[test]
fn a_byte_order_mark_is_no_part_of_the_program() {
    becomes("\u{feff}let a=1\n", "let a = 1\n");
    becomes("\u{feff}## Why.\nlet a=1_000\n", "## Why.\nlet a = 1_000\n");
    assert!(parse("let a\u{feff} = 1").is_err());
}

fn text(src: &str) -> String {
    let tree = parse(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    let StmtKind::Let { value, .. } = &tree[0].kind else { panic!("{src}") };
    let ExprKind::Str(s) = &value.kind else { panic!("{src}") };
    s.clone()
}

#[test]
fn a_raw_string_holds_what_was_pasted() {
    for (src, want) in [
        (r##"let a = """{"n": 1, "d": "\d+
 ${x} # no"}""""##, r##"{"n": 1, "d": "\d+
 ${x} # no"}"##),
        ("let a = \"\"\"\"\"\"", ""),
        ("let a = \"\"\"say \"hi\"\"\"\"", "say \"hi\""),
        ("let a = \"\"\"  one line  \"\"\"", "  one line  "),
        ("let a = \"\"\"\n{\n  \"a\": 1\n}\n\"\"\"", "{\n  \"a\": 1\n}"),
        ("let a = \"\"\"\n    {\n\n      \"a\": 1\n    }\n    \"\"\"", "{\n\n  \"a\": 1\n}"),
        // A paste at the left edge under an indented close loses nothing.
        ("let a = \"\"\"\n{\n  \"a\": 1\n}\n    \"\"\"", "{\n  \"a\": 1\n}"),
        ("let a = \"\"\"\n  x\n\n\"\"\"", "  x\n"),
        ("let a = \"\"\"\r\n  x\r\n  y\r\n  \"\"\"", "x\ny"),
        ("let a = \"\"\"one\n  two\n  \"\"\"", "one\ntwo"),
        ("let a = \"\"\"\n\"\"\"", ""),
        ("let a = \"\"\"\n   \"\"\"", ""),
        ("let a = \"\"\"\n\té\n\t\t日本\n\t\"\"\"", "é\n\t日本"),
    ] {
        assert_eq!(text(src), want, "{src}");
    }
}

#[test]
fn a_raw_string_keeps_the_lines_and_the_braces_around_it() {
    let tree = parse("let a = \"\"\"\n}\n\"\"\"\nlet b = \"${len(\"\"\"}\n\" # {\"\"\")} ${c}\"\nlet d = 1").unwrap();
    assert_eq!(tree.iter().map(|s| s.pos.line).collect::<Vec<_>>(), [1, 4, 6]);
    let e = parse("let a = 1\nlet b = \"\"\"{\n\"\"").unwrap_err();
    assert_eq!((e.line, e.message.as_str()), (2, "unterminated string"));
}
