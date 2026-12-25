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
        "let r = {\n  ...base,\n  \"odd key\": [1, 2],\n}",
    ] {
        let src = format!("{src}\n");
        assert_eq!(format_source(&src).unwrap(), src);
    }
}
