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


# annotations

def test_a_generic_type_that_was_never_declared():
    assert errors("let x: Unknown[num] = 1") == ["unknown type 'Unknown'"]


def test_an_intersection_with_an_unknown_side_says_so_once():
    assert errors("type R = {a: num}\nlet x: Nope & R = {a: 1}") == ["unknown type 'Nope'"]


def test_an_intersection_composes_records_only():
    assert "& composes records" in errors("let x: num & {a: num} = 1")[0]


def test_an_intersection_whose_sides_disagree_on_a_field():
    src = "type A = {a: num}\ntype B = {a: str}\nlet x: A & B = {a: 1}"
    assert "is num on one side of & and str on the other" in errors(src)[0]


def test_an_inner_type_parameter_does_not_hide_an_outer_one():
    ok("fn outer[T](x: T) -> T {\n  fn inner[U](y: U) -> T {\n    return x\n  }\n  return x\n}")


def test_a_generic_native_fn():
    ok("native fn pick[T](xs: T[]) -> T")


def test_a_native_parameter_wants_a_type():
    assert errors("native fn touch(path)") == ["native parameter 'path' needs a type"]


# statements

def test_yield_inside_a_match_arm():
    src = "fn g(x: num) {\n  match x {\n    1 => {\n      yield 1\n    }\n    _ => {\n      yield 2\n    }\n  }\n}"
    assert errors(src) == ["yield inside a match arm cannot suspend, use if"] * 2


def test_return_outside_a_function():
    assert errors("return 1") == ["return outside a function"]


# patterns

def test_a_missing_pattern_against_something_that_is_never_missing():
    assert errors("let x = 1\nmatch x {\n  missing => 1\n  _ => 2\n}") == [
        "num can never be missing"
    ]


def test_a_literal_pattern_outside_a_literal_type():
    src = 'type S = "a"\nlet s: S = "a"\nmatch s {\n  "b" => 1\n  _ => 2\n}'
    assert errors(src) == ['"b" can never match S']


def test_a_literal_pattern_of_the_wrong_kind():
    assert errors('let x = 1\nmatch x {\n  "a" => 1\n  _ => 2\n}') == [
        "a str literal can never match num"
    ]


def test_a_literal_pattern_matches_through_a_refinement():
    ok("type P = num where it > 0\nlet p: P = 1\nmatch p {\n  1 => 1\n  _ => 2\n}")


def test_a_record_pattern_narrows_an_optional_subject():
    ok("fn f(r: {a: num}?) -> num {\n  match r {\n    {a} => a\n    _ => 0\n  }\n}")


def test_a_list_pattern_narrows_an_optional_subject():
    ok("fn f(xs: num[]?) -> num {\n  match xs {\n    [a] => a\n    _ => 0\n  }\n}")


def test_destructuring_something_that_is_not_a_record():
    assert errors("let x = 1\nlet {a} = x") == ["cannot destructure num as a record"]


def test_destructuring_something_that_is_not_a_list():
    assert errors("let x = 1\nlet [a] = x") == ["cannot destructure num as a list"]


def test_a_literal_pattern_matching_its_literal_type():
    ok('type S = "a"\nlet s: S = "a"\nmatch s {\n  "a" => 1\n}')


def test_destructuring_a_value_of_unknown_type_says_nothing():
    ok("let {a} = sum")
    ok("let [a] = sum")
    ok("let {a, ...rest} = sum")


def test_the_rest_of_a_failed_record_destructure_still_binds():
    assert errors("let x = 1\nlet {a, ...rest} = x") == ["cannot destructure num as a record"]


# expressions

def test_a_list_holds_one_type():
    assert "list elements must share a type" in errors('let xs = [1, "a"]')[0]


def test_spreading_a_value_of_unknown_type_says_nothing():
    ok("let r = {...sum}")


def test_a_field_of_a_value_of_unknown_type_says_nothing():
    ok("sum.a")


def test_converting_to_a_type_that_does_not_resolve_says_so_once():
    assert errors("let x = 1 as Nope") == ["unknown type 'Nope'"]


def test_a_match_on_perceptual_evidence_wants_a_confidence_level():
    src = 'let r = image("a").find("cat")[0]\nmatch r {\n  _ => 1\n}'
    assert errors(src) == ["match on perceptual evidence needs a confidence level first"]


def test_a_node_the_checker_cannot_type():
    from monty import ast as A

    checker = Checker()
    checker.check_program(parse("let z = 1"))
    checker.expr(A.PWild(line=1))
    assert checker.result.diags[-1].message == "cannot type PWild"


def test_estimate_operator_types():
    assert top_type("let d = 1 to 10", "d") == "Dist[num]"
    ok("let d = 1 to 10\nlet q = p(d > 5)")
    assert "'to' wants two numbers" in errors('"a" to 1')[0]
    assert "'to' wants two numbers" in errors("(1 to 2) to 3" if False else "let d = gauss(0, 1) to 2")[0]
