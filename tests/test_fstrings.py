"""f-strings, anonymous fn expressions and reduce."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.parser import parse


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


# f-strings


def test_interpolation(run):
    assert run('let name = "Ada"\nf"hi {name}, {1 + 2}"') == "hi Ada, 3"


def test_strings_insert_raw_other_values_canonical(run):
    assert run('f"{[1, 2]} and {true} and {missing}"') == "[1, 2] and true and missing"


def test_escaped_braces(run):
    assert run('f"{{not an expr}} {1}"') == "{not an expr} 1"


def test_escapes_and_nested_strings(run):
    assert run('f"a\\n{"b" + "c"}"') == "a\nbc"


def test_nested_record_literal(run):
    assert run('f"{ {a: 1}.a }"') == "1"


def test_single_close_brace_is_an_error():
    with pytest.raises(MontyError, match="single '}'"):
        parse('f"oops}"')


def test_empty_interpolation_is_an_error():
    with pytest.raises(MontyError, match="empty interpolation"):
        parse('f"{}"')


def test_unterminated_interpolation():
    with pytest.raises(MontyError, match="unterminated interpolation"):
        parse('f"{1 + "')


def test_fstring_type_is_str():
    assert errors('let s: str = f"{1}"') == []


def test_fstring_checks_inner_expressions():
    assert "unknown name" in errors('f"{nope}"')[0]


def test_fstring_formats_canonically():
    src = 'let s = f"hi {name}, {{lit}} total {r.total * 2}"\n'
    pre = "let name = \"x\"\nlet r = {total: 1}\n"
    assert format_source(pre + src) == pre + src


# anonymous fns and reduce


def test_map_with_anonymous_fn(run):
    assert run('["a", "bb"].map(fn(s: str) -> num { return len(s) })') == [1.0, 2.0]


def test_filter_with_anonymous_fn(run):
    assert run("[1, 2, 3, 4].filter(fn(x: num) -> bool { return x > 2 })") == [3.0, 4.0]


def test_reduce(run):
    assert run("[1, 2, 3, 4].reduce(fn(a: num, x: num) -> num { return a + x }, 0)") == 10.0


def test_reduce_changes_accumulator_type(run):
    src = '[1, 2].reduce(fn(a: str, x: num) -> str { return a + str(x) }, "")'
    assert run(src) == "12"


def test_anonymous_fn_closes_over_scope(run):
    src = (
        "let factor = 3\n"
        "let xs = [1, 2]\n"
        "xs.map(fn(x: num) -> num { return x * factor })"
    )
    assert run(src) == [3.0, 6.0]


def test_anonymous_fn_needs_annotations():
    assert "needs a type annotation" in errors("[1].map(fn(x) { return x })")[0]


def test_anonymous_fn_return_type_checks():
    src = "let f: fn(num) -> num = fn(x: num) { return x + 1 }"
    assert errors(src) == []
    bad = 'let f: fn(num) -> num = fn(x: num) { return "s" }'
    assert errors(bad) != []


def test_reduce_type_mismatch():
    bad = '[1, 2].reduce(fn(a: num, x: num) -> num { return a + x }, "zero")'
    assert any("reduce" in m or "wants" in m for m in errors(bad))
