"""Named arguments, parameter defaults, and destructuring."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.parser import parse


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


TOTAL = (
    "fn total(base: num, rate: num = 0, bonus: num = 1) -> num {\n"
    "  return base * (1 + rate) * bonus\n"
    "}\n"
)


# named arguments and defaults


def test_defaults_fill(run):
    assert run(TOTAL + "total(100)") == 100.0


def test_named_arguments(run):
    assert run(TOTAL + "total(100, rate: 0.5)") == 150.0
    assert run(TOTAL + "total(100, bonus: 2)") == 200.0
    assert run(TOTAL + "total(100, bonus: 2, rate: 0.5)") == 300.0


def test_positional_still_works(run):
    assert run(TOTAL + "total(100, 0.5, 2)") == 300.0


def test_default_evaluated_at_call_time_in_defining_scope(run):
    src = (
        "let base_rate = 0.5\n"
        "fn f(x: num, rate: num = base_rate) -> num {\n"
        "  return x * rate\n"
        "}\n"
        "f(10)"
    )
    assert run(src) == 5.0


def test_missing_required_argument():
    assert "missing argument 'base'" in errors(TOTAL + "total()")[0]


def test_unknown_named_argument():
    assert "no parameter 'ratee'" in errors(TOTAL + "total(1, ratee: 2)")[0]


def test_duplicate_argument():
    assert "given twice" in errors(TOTAL + "total(1, 2, rate: 3)")[0]


def test_named_argument_type_checks():
    assert "argument wants num" in errors(TOTAL + 'total(1, rate: "x")')[0]


def test_default_must_fit_annotation():
    assert "the default for 'rate'" in errors('fn f(rate: num = "x") { }')[0]


def test_default_cannot_precede_required():
    with pytest.raises(MontyError, match="without a default follows"):
        parse("fn f(a: num = 1, b: num) { }")


def test_fn_value_calls_stay_positional():
    src = TOTAL + "let g: fn(num, num, num) -> num = total\ng(1, 2, 3)"
    assert errors(src) == []
    src2 = "fn apply(f: fn(num) -> num, x: num) -> num { return f(x) }\napply(fn(v: num) -> num { return v }, 1)"
    assert errors(src2) == []


# destructuring


def test_record_destructuring(run):
    assert run('let {a, b: renamed} = {a: 1, b: 2}\na + renamed') == 3.0


def test_record_rest(run):
    assert run("let {a, ...rest} = {a: 1, b: 2, c: 3}\nrest") == {"b": 2.0, "c": 3.0}


def test_list_destructuring(run):
    assert run("let [x, y] = [1, 2]\nx * 10 + y") == 12.0


def test_list_rest(run):
    assert run("let [first, ...rest] = [1, 2, 3]\nrest") == [2.0, 3.0]


def test_nested_destructuring(run):
    assert run("let {a: [x, y]} = {a: [1, 2]}\nx + y") == 3.0


def test_length_mismatch_is_a_runtime_failure(run):
    with pytest.raises(MontyError, match="list of 3 into 2 names"):
        run("let [x, y] = [1, 2, 3]")


def test_missing_field_is_a_runtime_failure(run):
    with pytest.raises(MontyError, match="no field 'b'"):
        run("let {b} = {a: 1}")


def test_unknown_field_is_a_static_error():
    assert "record has no field 'z'" in errors("let {z} = {a: 1}")[0]


def test_destructured_types_flow():
    src = 'let {a} = {a: 1}\nlet s: str = a'
    assert "wants str" in errors(src)[0]


def test_param_destructuring(run):
    src = (
        "fn line_total({qty, unit}: {qty: num, sku: str, unit: num}) -> num {\n"
        "  return qty * unit\n"
        "}\n"
        'line_total({qty: 2, sku: "A", unit: 5})'
    )
    assert run(src) == 10.0


def test_for_loop_destructuring(run):
    src = (
        "let t = 0\n"
        "for {qty, unit} in [{qty: 2, unit: 10}, {qty: 1, unit: 5}] {\n"
        "  t = t + qty * unit\n"
        "}\n"
        "t"
    )
    assert run(src) == 25.0


def test_rest_must_come_last():
    with pytest.raises(MontyError, match="comes last"):
        parse("let [...rest, last] = xs")


def test_patterns_format_canonically():
    src = (
        "fn line_total({qty, unit}: {qty: num, unit: num}) -> num {\n"
        "  return qty * unit\n"
        "}\n"
        "\n"
        "fn total(base: num, rate: num = 0) -> num {\n"
        "  return base * (1 + rate)\n"
        "}\n"
        "\n"
        "let {a, b: renamed, ...rest} = {a: 1, b: 2, c: 3}\n"
        "let [x, ...others] = [1, 2, 3]\n"
        "for {qty} in [{qty: 1}] {\n"
        "  print(qty)\n"
        "}\n"
    )
    assert format_source(src) == src


# expression-bodied functions


def test_arrow_lambdas_run(run):
    src = 'let kept = "a\\nbb\\n\\nccc".split("\\n").filter(fn(line: str) => len(line) > 0)\nkept'
    assert run(src) == ["a", "bb", "ccc"]
    assert run("let add = fn(a: num, b: num) => a + b\nadd(2, 3)") == 5


def test_arrow_named_functions_run(run):
    assert run("fn double(n: num) => n * 2\ndouble(21)") == 42


def test_arrow_body_may_be_a_record(run):
    assert run("let make = fn(n: num) => {value: n}\nmake(3)") == {"value": 3.0}


def test_arrow_bodies_are_type_checked():
    assert "return type mismatch" in errors("fn bad(n: num) -> num => \"text\"")[0]


def test_arrow_and_block_forms_format_as_written():
    src = (
        "fn double(n: num) => n * 2\n"
        "\n"
        "fn triple(n: num) -> num {\n"
        "  return n * 3\n"
        "}\n"
        "\n"
        "let kept = xs.filter(fn(line: str) => len(line) > 0)\n"
    )
    assert format_source(src) == src


def test_arrow_takes_one_expression_only(run):
    with pytest.raises(MontyError):
        run("fn f(n: num) => let x = 1")
