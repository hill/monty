import pytest

from monty.check import Checker
from monty.errors import MontyCheckError, MontyError
from monty.parser import parse
from monty.types import pretty_type


def diags(src: str):
    return Checker().check_program(parse(src)).diags


def errors(src: str) -> list[str]:
    return [d.message for d in diags(src)]


def ok(src: str):
    assert errors(src) == []


def top_type(src: str, name: str) -> str:
    checker = Checker()
    result = checker.check_program(parse(src))
    assert result.diags == []
    return pretty_type(checker.module[name].type)


# inference

def test_let_inference():
    assert top_type("let x = 3", "x") == "num"
    assert top_type('let s = "hi"', "s") == "str"
    assert top_type("let d = gauss(1, 2)", "d") == "Dist[num]"
    assert top_type("let t = 3s", "t") == "dur"
    assert top_type("let xs = [1, 2]", "xs") == "num[]"
    assert top_type("let r = {a: 1, b: true}", "r") == "{a: num, b: bool}"


def test_fn_types():
    assert (
        top_type("fn f(x: num) -> num { return x + 1 }", "f") == "fn(x: num) -> num"
    )
    assert top_type("fn f(x: num) { return x > 0 }", "f") == "fn(x: num) -> bool"
    assert top_type("fn f(x: num) { print(x) }", "f") == "fn(x: num) -> nil"


def test_recursion_infers():
    ok("fn fib(n: num) { if n < 2 { return n } return fib(n - 1) + fib(n - 2) }")


def test_param_annotation_required():
    assert any("needs a type annotation" in m for m in errors("fn f(x) { return x }"))


def test_generics():
    assert top_type('let d = choice(["a", "b"])', "d") == "Dist[str]"
    assert top_type("let s = sample(choice([1, 2]))", "s") == "num"
    assert (
        top_type("fn d(x: num) -> num { return x * 2 }\nlet ys = [1].map(d)", "ys")
        == "num[]"
    )


# errors

def test_unknown_name():
    assert any("unknown name" in m for m in errors("nope"))


def test_condition_must_be_bool():
    assert any("condition must be a bool" in m for m in errors("if 1 { }"))


def test_dist_condition_needs_confidence():
    msgs = errors("if gauss(0, 1) > 0 { }")
    assert any("confidence level" in m for m in msgs)


def test_arith_mismatch():
    assert any("cannot +" in m for m in errors('1 + "a"'))
    assert any("cannot" in m for m in errors("1s + 2"))
    assert any("cannot" in m for m in errors("2s % 2s"))


def test_dur_arith_allowed():
    ok("let a = 1s + 2s\nlet b = 2s * 3\nlet c = 4s / 2s\nlet d = c + 1")


def test_annotation_mismatch():
    assert any("wants num" in m for m in errors('let x: num = "hi"'))


def test_wrong_arg():
    assert any("argument wants num" in m for m in errors('gauss("a", 1)'))


def test_errors_accumulate():
    assert len(errors("nope\nalso_nope\nif 1 { }")) == 3


def test_mean_of_bool_dist():
    assert any("numeric" in m for m in errors("mean(bernoulli(0.5))"))


def test_boxplot_and_density_require_numeric_distributions():
    assert any("numeric" in m for m in errors("boxplot(bernoulli(0.5))"))
    assert any("numeric" in m for m in errors('density(choice(["a", "b"]))'))


def test_at_on_raw_dist():
    assert any("evidence" in m for m in errors("gauss(0, 1) @ 0.9"))


def test_dist_str_concat_rejected():
    assert any("cannot" in m for m in errors('choice(["a"]) + "b"'))


def test_record_unknown_field():
    assert any("no field" in m for m in errors("let r = {a: 1}\nr.b"))
    assert any("no field" in m for m in errors("let r = {a: 1}\nr.b = 2"))


def test_missing_comparison():
    ok("let x = missing\nprint(x == missing)")
    assert any("can never be missing" in m for m in errors("let x = 1\nx == missing"))


# narrowing

def test_narrowing_keeps_receipts_shape(run):
    ok(
        """
fn f(t: num?) -> num {
  if t == missing { return 0 }
  else { return t + 1 }
}
"""
    )


def test_no_narrowing_without_check():
    assert any(
        "cannot +" in m
        for m in errors("fn f(t: num?) -> num { return t + 1 }")
    )


# runtime integration

def test_run_raises_check_error(run):
    with pytest.raises(MontyCheckError):
        run("if 1 { }")
    with pytest.raises(MontyError, match="unknown name"):
        run("nope")


def test_failed_check_rolls_back_env(run):
    with pytest.raises(MontyError):
        run("let ghost = 1\nnope")
    with pytest.raises(MontyError, match="unknown name"):
        run("ghost")


def test_repl_env_persists(run):
    run("let x = 2")
    assert run("x + 1") == 3.0


def test_estimate_operator_types():
    assert top_type("let d = 1 to 10", "d") == "Dist[num]"
    ok("let d = 1 to 10\nlet q = p(d > 5)")
    assert "'to' wants two numbers" in errors('"a" to 1')[0]
    assert "'to' wants two numbers" in errors("(1 to 2) to 3" if False else "let d = gauss(0, 1) to 2")[0]
