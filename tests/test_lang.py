import pytest

from monty.errors import MontyError
from monty.values import MISSING, Duration


def test_arithmetic(run):
    assert run("1 + 2 * 3") == 7.0
    assert run("(1 + 2) * 3") == 9.0
    assert run("10 % 3") == 1.0
    assert run("-4 + 1") == -3.0


def test_division_by_zero(run):
    with pytest.raises(MontyError, match="division by zero"):
        run("1 / 0")


def test_let_and_assign(run):
    assert run("let x = 2\nx = x + 3\nx") == 5.0


def test_strings(run):
    assert run('"foo" + "bar"') == "foobar"
    assert run('"hello"[1]') == "e"
    assert run('"ell" in "hello"') is True


def test_bools_and_comparison(run):
    assert run("3 > 2 and 1 <= 1") is True
    assert run("not (1 == 2)") is True
    assert run("true or false") is True


def test_missing(run):
    assert run("missing") is MISSING
    assert run("missing == missing") is True


def test_lists(run):
    assert run("[1, 2, 3][1]") == 2.0
    assert run("len([1, 2] + [3])") == 3.0
    assert run("[10, 20, 30][1:3]") == [20.0, 30.0]
    assert run("2 in [1, 2]") is True


def test_records(run):
    assert run("let r = {a: 1, b: 2}\nr.a + r.b") == 3.0
    assert run('let r = {a: 1}\nr.a = 5\nr["a"]') == 5.0


def test_functions_and_closures(run):
    src = """
fn adder(n: num) {
  fn add(x: num) { return x + n }
  return add
}
let add2 = adder(2)
add2(5)
"""
    assert run(src) == 7.0


def test_recursion(run):
    src = """
fn fib(n: num) {
  if n < 2 { return n }
  return fib(n - 1) + fib(n - 2)
}
fib(10)
"""
    assert run(src) == 55.0


def test_if_else_chain(run):
    src = """
fn grade(x: num) {
  if x > 90 { return "a" }
  else if x > 80 { return "b" }
  else { return "c" }
}
grade(85)
"""
    assert run(src) == "b"


def test_for_loop(run):
    assert run("let t = 0\nfor x in range(5) { t = t + x }\nt") == 10.0


def test_durations(run):
    assert run("3.5s") == Duration(3.5)
    assert run("1s + 2s") == Duration(3.0)
    assert run("2s * 3") == Duration(6.0)
    assert run("2s < 3s") is True




def test_map_filter(run):
    src = """
fn double(x: num) { return x * 2 }
[1, 2, 3].map(double)
"""
    assert run(src) == [2.0, 4.0, 6.0]


def test_to_is_reserved_and_does_not_chain(run):
    with pytest.raises(MontyError, match="expected a name"):
        run("let to = 1")
    with pytest.raises(MontyError, match="does not chain"):
        run("1 to 2 to 3")


def test_string_presentation_round_trips(run):
    from monty.values import pretty

    assert pretty('a"b') == '"a\\"b"'
    assert pretty("line\nbreak") == '"line\\nbreak"'
    assert run(pretty('a"b\n\t')) == 'a"b\n\t'


def test_shadowed_builtin_error_names_the_binding(run):
    from monty.errors import MontyError

    with pytest.raises(MontyError, match="shadowing the builtin 'p'"):
        run("let p = 0.5\np(gauss(0, 1) > 0)")


def test_ord_and_chr_are_inverses(run):
    assert run('ord("A")') == 65.0
    assert run("chr(233)") == "é"
    assert run('chr(ord("🎉"))') == "🎉"
    with pytest.raises(MontyError, match="single character"):
        run('ord("ab")')
    with pytest.raises(MontyError, match="no character"):
        run("chr(-1)")


def test_json_str_serialises(run):
    assert run('json_str(json_of({a: 1, b: "x"}))') == '{"a": 1, "b": "x"}'
    assert run('json_str(json_text("[1.5, null]"))') == "[1.5, null]"
    assert run('json_str(json_text("{\\"deep\\": [1, 2]}"))') == '{"deep": [1, 2]}'


def test_near_is_approximate_equality(run):
    assert run("0.1 + 0.2 near 0.3") is True
    assert run("0.1 + 0.2 == 0.3") is False
    assert run("3.5 near 3.4") is False
    assert run("1000000 near 1000001") is True
    assert run("0 near 0") is True
    assert run("3.5 near 3.4 within 0.2") is True
    assert run("3.5 near 3.4 within 0.05") is False
    assert run("90s near 90.00001s") is True
    assert run("1s near 2s within 0.5s") is False


def test_near_lifts_over_distributions(run):
    assert run("p((1 to 9) near 5 within 100)") == 1.0
    assert run("p(gauss(0, 1) near 1000 within 0.1)") == 0.0


def test_near_refuses_what_has_no_default(run):
    from monty.errors import MontyCheckError

    with pytest.raises(MontyCheckError, match="near wants num, got dur"):
        run("2s near 2")
    with pytest.raises(MontyCheckError, match="near's within wants dur"):
        run("2s near 3s within 1")
    with pytest.raises(MontyCheckError, match="meaning has no default tolerance"):
        run('"cat" near "kitten"')
    with pytest.raises(MontyCheckError, match="near wants num, got bool"):
        run("1 near 2 near 3")


def test_a_failed_near_assert_shows_both_values(run):
    with pytest.raises(MontyError) as caught:
        run("assert 0.31 near 0.3")
    message = str(caught.value)
    assert "left:  0.31" in message
    assert "right: 0.3" in message
