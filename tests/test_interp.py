"""What the interpreter refuses at run time.

Nearly every program reaches the interpreter having passed the checker,
so these refusals are hard to provoke through `run`. `bare` executes a
parsed program without checking it, which is the only way to hand the
interpreter a shape it would otherwise never see. The refusals still
matter: a Json value, a native package or a REPL line can carry any of
these shapes past the checker in real use.
"""

import pytest

from monty import ast as A
from monty.errors import MontyError
from monty.interp import Env, Interpreter, binary, match_value
from monty.parser import parse
from monty.values import MISSING, Duration, Module


def bare(src: str):
    """Execute without checking. Returns the last statement's value."""
    interp = Interpreter()
    result = None
    for stmt in parse(src):
        result = interp.exec(stmt, interp.globals)
    return result


def refuses(src: str, message: str):
    with pytest.raises(MontyError, match=message):
        bare(src)


def pattern(src: str):
    """The pattern of a one-arm match."""
    return parse(f"match x {{\n  {src} => 1\n}}")[0].expr.arms[0].pattern


def drained(src: str, call: str) -> list:
    """Everything a generator yields. A stream is lazy, so nothing in the
    body runs until a loop pulls on it."""
    return bare(f"{src}\nlet out = []\nfor x in {call} {{\n  out = out + [x]\n}}\nout")


# operators


def test_an_operator_the_interpreter_does_not_know():
    with pytest.raises(MontyError, match="unknown operator"):
        binary("^", 1.0, 2.0, 1)


def test_arithmetic_between_kinds_that_do_not_combine():
    with pytest.raises(MontyError, match=r"cannot \+"):
        binary("+", 1.0, "a", 1)


def test_two_durations_do_not_multiply():
    with pytest.raises(MontyError, match=r"cannot \*"):
        binary("*", Duration(2), Duration(3), 1)


def test_values_that_do_not_order():
    with pytest.raises(MontyError, match="cannot compare"):
        binary("<", "a", 1.0, 1)


# patterns


def test_a_literal_pattern_never_matches_missing():
    assert match_value(pattern("1"), MISSING) is None


def test_a_record_pattern_matches_records_only():
    assert match_value(pattern("{a}"), 1.0) is None


def test_a_record_pattern_wants_every_field_it_names():
    assert match_value(pattern("{a}"), {"b": 1.0}) is None


def test_a_record_pattern_gathers_the_rest():
    bound = match_value(pattern("{a, ...rest}"), {"a": 1.0, "b": 2.0})
    assert bound == {"a": 1.0, "rest": {"b": 2.0}}


def test_a_field_that_does_not_match_fails_the_whole_record():
    assert match_value(pattern("{a: 1}"), {"a": 2.0}) is None


def test_a_list_pattern_matches_lists_only():
    assert match_value(pattern("[a]"), 1.0) is None


def test_a_list_pattern_with_a_rest_still_wants_its_named_items():
    assert match_value(pattern("[a, b, ...rest]"), [1.0]) is None


def test_a_list_pattern_gathers_the_rest():
    assert match_value(pattern("[a, ...rest]"), [1.0, 2.0]) == {"a": 1.0, "rest": [2.0]}


def test_an_item_that_does_not_match_fails_the_whole_list():
    assert match_value(pattern("[1, b]"), [2.0, 3.0]) is None


def test_a_node_that_is_not_a_pattern_matches_nothing():
    assert match_value(A.Num(1.0, line=1), 1.0) is None


# statements


def test_a_foreign_block_reports_its_own_line():
    with pytest.raises(MontyError) as caught:
        bare('foreign "no_such_library_anywhere" {\n  fn f()\n}')
    assert caught.value.line == 2


def test_a_hook_outside_monty_test_does_nothing():
    assert bare("before {\n  fail(\"never runs\")\n}") is None


def test_a_loop_wants_something_to_loop_over():
    refuses("for x in 1 {\n}", "cannot loop over")


def test_a_type_alias_naming_something_unknown():
    refuses("type X = Unknown", "Unknown")


def test_a_string_loops_over_its_characters():
    assert bare('let out = []\nfor c in "ab" {\n  out = out + [c]\n}\nout') == ["a", "b"]


def test_a_loop_that_never_ends_is_stopped(monkeypatch):
    monkeypatch.setattr("monty.interp.LOOP_LIMIT", 10)
    refuses("while true {\n  let x = 1\n}", "this loop does not end")


# generators


def test_a_generator_loop_that_ends_on_its_own():
    src = "fn g() {\n  let i = 0\n  while i < 3 {\n    yield i\n    i = i + 1\n  }\n}"
    assert drained(src, "g()") == [0.0, 1.0, 2.0]


def test_a_generator_loops_over_a_string():
    src = 'fn g() {\n  for c in "ab" {\n    yield c\n  }\n}'
    assert drained(src, "g()") == ["a", "b"]


def test_a_generator_loop_wants_something_to_loop_over():
    with pytest.raises(MontyError, match="cannot loop over"):
        drained("fn g() {\n  for x in 1 {\n    yield x\n  }\n}", "g()")


def test_a_generator_loop_destructures_each_item():
    src = "let rows = [{a: 1}]\nfn g() {\n  for {a} in rows {\n    yield a\n  }\n}"
    assert drained(src, "g()") == [1.0]


# expressions


def test_only_a_record_spreads():
    refuses("{...1}", "can only spread a record")


def test_negating_something_that_is_not_a_number():
    refuses('-"a"', "cannot negate")


def test_or_with_a_distribution_on_its_right():
    from monty import dist as D

    assert isinstance(bare("false or bernoulli(0.5)"), D.Dist)


def test_and_with_a_distribution_on_its_left():
    """A distribution settles nothing, so the right side runs anyway."""
    from monty import dist as D

    assert isinstance(bare("bernoulli(0.5) and true"), D.Dist)


def test_a_module_that_has_no_such_name():
    interp = Interpreter()
    interp.globals.declare("m", Module("m", {}))
    with pytest.raises(MontyError, match="module 'm' has no 'nope'"):
        interp.eval(parse("m.nope")[0].expr, interp.globals)


def test_a_module_that_has_no_such_method():
    interp = Interpreter()
    interp.globals.declare("m", Module("m", {}))
    with pytest.raises(MontyError, match="module 'm' has no 'nope'"):
        interp.eval(parse("m.nope()")[0].expr, interp.globals)


def test_a_record_that_has_no_such_field():
    refuses("{a: 1}.b", "record has no field 'b'")


def test_a_field_read_from_something_with_no_fields():
    refuses("true.b", "has no field 'b'")


def test_an_index_that_names_no_field():
    refuses('{a: 1}["b"]', "record has no field 'b'")


def test_indexing_something_that_does_not_hold_items():
    refuses("true[0]", "cannot index")


def test_a_match_that_no_arm_covers():
    refuses("match 5 {\n  1 => 1\n}", "no arm matched")


def test_slicing_something_that_has_no_parts():
    refuses("true[0:1]", "cannot slice")


def test_a_node_the_interpreter_cannot_evaluate():
    with pytest.raises(MontyError, match="cannot evaluate"):
        Interpreter().eval(A.PWild(line=1), Env())


# calls


def test_more_arguments_than_parameters():
    refuses("fn f(a) {\n}\nf(1, 2)", "wants at most 1 arguments")


def test_a_named_argument_no_parameter_answers_to():
    refuses("fn f(a) {\n}\nf(b: 1)", "has no parameter 'b'")


def test_an_argument_given_twice():
    refuses("fn f(a) {\n}\nf(1, a: 2)", "given twice")


def test_an_argument_left_out():
    refuses("fn f(a) {\n}\nf()", "missing argument")


def test_calling_something_that_is_not_a_function():
    refuses("let x = 1\nx()", "is not callable")


# methods


def test_a_record_that_has_no_such_method():
    refuses("{a: 1}.nope()", "record has no 'nope'")


def test_a_method_called_with_the_wrong_arguments():
    refuses("fn g() {\n  yield 1\n}\ng().take()", "take:")


def test_a_string_method_nobody_defines():
    refuses('"a".nope()', "has no method 'nope'")


def test_a_list_method_nobody_defines():
    refuses("[1].nope()", "has no method 'nope'")
