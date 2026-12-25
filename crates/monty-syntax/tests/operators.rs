use monty_syntax::ast::{BinOp, Expr, ExprKind, StmtKind, UnOp};
use monty_syntax::format::format_source;
use monty_syntax::parse;

fn expr(src: &str) -> Expr {
    match parse(src).unwrap().remove(0).kind {
        StmtKind::Expr(e) => e,
        other => panic!("{other:?}"),
    }
}

#[test]
fn power_binds_as_mathematics_writes_it() {
    let ExprKind::Unary(UnOp::Neg, inner) = expr("-x ** 2").kind else { panic!() };
    assert!(matches!(inner.kind, ExprKind::Binary(BinOp::Pow, ..)));
    let ExprKind::Binary(BinOp::Pow, _, right) = expr("2 ** 3 ** 2").kind else { panic!() };
    assert!(matches!(right.kind, ExprKind::Binary(BinOp::Pow, ..)));
    let ExprKind::Binary(BinOp::Mul, ..) = expr("a * b ** 2").kind else { panic!() };
}

#[test]
fn these_format_to_themselves() {
    for src in [
        "-x ** 2",
        "(-x) ** 2",
        "x ** -1",
        "(a ** b) ** c",
        "a ** b ** c",
        "(a + b) ** 2",
        "a?.b",
        "a?.b?.c(1)?.d",
        "a.b?.c ?? 0",
        "f(\n  1,\n  name: 2,\n)",
        "x |> f(\n  1,\n)",
        "{\n  a: 1, b: 2,\n  c: {d: 3},\n}",
        "{a: 1, b: 2}",
        "let css = \"\n  a {\n    b: \\\\n;\n  }\n\"",
        "let t = \"${f(\"x\")}\n${y}\"",
        "let s = \"a\\nb\"",
        "let m = match x {\n  1 => {...r, a: 2}\n  2 => {a: 1}\n  _ => ({})\n}",
        "let r = {\n  ...base,\n  \"odd key\": [1, 2],\n}",
    ] {
        let src = format!("{src}\n");
        assert_eq!(format_source(&src).unwrap(), src);
    }
}

#[test]
fn a_duration_in_another_unit_says_how_to_write_it() {
    for (src, hint) in [("1h", "3600s"), ("250ms", "0.25s"), ("2d", "172800s")] {
        assert_eq!(parse(src).unwrap_err().hint.as_deref(), Some(hint));
    }
}

#[test]
fn a_bare_pipe_ends_with_its_line() {
    assert_eq!(parse("x |> len\n(1, 2)").unwrap().len(), 2);
    assert_eq!(parse("x |> f(\n1\n)").unwrap().len(), 1);
}
