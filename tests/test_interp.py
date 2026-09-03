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
        binary("$", 1.0, 2.0, 1)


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


def test_a_count_that_is_not_a_whole_number():
    refuses("[1, 2].chunk(1.5)", "chunk wants a whole size")
    refuses("[1, 2].take(-1)", "take wants a whole count")
    refuses("[1, 2].drop(-1)", "drop wants a whole count")


def test_chunking_by_zero_would_never_finish():
    refuses("[1, 2].chunk(0)", "at least 1")


def test_flat_map_whose_function_returns_a_bare_value():
    refuses("[1].flat_map(fn(n) => n)", "returning a list")


def test_counting_an_empty_substring_would_never_end():
    refuses('"aa".count("")', "non-empty string")


def test_a_pattern_the_regex_engine_rejects():
    refuses('"a".find_all("[")', "bad pattern")


def test_sort_keeps_equal_keys_in_the_order_they_arrived():
    src = """
let rows = [{k: 1, tag: "a"}, {k: 0, tag: "b"}, {k: 1, tag: "c"}]
rows.sort(by: fn(r) => r.k).map(fn(r) => r.tag)
"""
    assert bare(src) == ["b", "a", "c"]


def test_unique_and_index_of_tell_a_bool_from_the_number_beside_it():
    # Both sides of monty_eq carry the type test, so a stored true does not
    # swallow the 1 that follows it whichever way the comparison falls.
    assert bare("[true, 1, true].unique()") == [True, 1.0]
    assert bare("[true, 1].index_of(1)") == 1.0
    assert bare("[1, true].index_of(true)") == 1.0
    assert bare("1 == true") is False
    assert bare("true == 1") is False


def test_the_extremes_of_a_list_of_durations():
    assert bare("[30s, 5s].min()") == Duration(5.0)
    assert bare("[30s, 5s].max()") == Duration(30.0)
    assert bare("let e: dur[] = []\ne.min()") is MISSING


def test_a_window_or_a_stride_of_zero_would_never_finish():
    refuses("[1, 2].windows(0)", "windows wants a size of at least 1")
    refuses("[1, 2].stride(0)", "stride wants a step of at least 1")
    refuses("[1, 2].windows(1.5)", "windows wants a whole size")
    refuses("[1, 2].stride(-1)", "stride wants a whole step")


def test_a_window_wider_than_the_list_gives_none():
    assert bare("[1, 2].windows(3)") == []
    assert bare("[1, 2].windows(2)") == [[1.0, 2.0]]
    assert bare("[].pairs()") == []
    assert bare("[1].pairs()") == []


def test_compact_keeps_a_false_that_a_truth_test_would_drop():
    # Only `missing` goes. Every other falsy-looking value is a value.
    assert bare("[true, missing, false].compact()") == [True, False]
    assert bare("[0, missing, 1].compact()") == [0.0, 1.0]
    assert bare('["", missing].compact()') == [""]


def test_unique_by_a_key_keeps_the_first_of_each():
    src = """
let rows = [{k: 1, tag: "a"}, {k: 2, tag: "b"}, {k: 1, tag: "c"}]
rows.unique(by: fn(r) => r.k).map(fn(r) => r.tag)
"""
    assert bare(src) == ["a", "b"]


def test_unique_by_a_key_tells_a_bool_from_the_number_beside_it():
    src = "[true, 1, true].unique(by: fn(x) => x)"
    assert bare(src) == [True, 1.0]


def test_chunk_by_a_key_groups_neighbours_and_not_the_whole_list():
    assert bare("[1, 1, 2, 1].chunk(by: fn(n) => n)") == [[1.0, 1.0], [2.0], [1.0]]
    assert bare("[].chunk(by: fn(n) => n)") == []
    assert bare("[1].chunk(by: fn(n) => n)") == [[1.0]]


def test_chunk_by_a_key_starts_a_run_on_the_key_and_not_the_value():
    src = """
let rows = [{k: 1, tag: "a"}, {k: 1, tag: "b"}, {k: 2, tag: "c"}]
rows.chunk(by: fn(r) => r.k).map(fn(g) => len(g))
"""
    assert bare(src) == [2.0, 1.0]


def test_stride_counts_from_the_first_element():
    assert bare("[1, 2, 3, 4, 5].stride(2)") == [1.0, 3.0, 5.0]
    assert bare("[1, 2, 3].stride(1)") == [1.0, 2.0, 3.0]
    assert bare("[1, 2, 3].stride(9)") == [1.0]
    assert bare("[].stride(2)") == []


def test_range_steps_and_counts_down_only_when_told_to():
    assert bare("range(0, 6, 2)") == [0.0, 2.0, 4.0]
    assert bare("range(6, 0, -2)") == [6.0, 4.0, 2.0]
    assert bare("range(5, 0)") == []
    assert bare("range(0, 5, 20)") == [0.0]
    assert bare("range(0)") == []


def test_a_range_that_never_reaches_its_end():
    refuses("range(0, 5, 0)", "range wants a whole step other than 0")
    refuses("range(0, 5, 0.5)", "range wants a whole step other than 0")


@pytest.mark.parametrize("source", ["range(0.5, 3)", "range(0, 3.5)"])
def test_a_range_needs_whole_bounds(source):
    refuses(source, "range wants whole bounds")


@pytest.mark.parametrize("source", ["bernoulli(0.5) @ -0.1", "bernoulli(0.5) @ 1.1"])
def test_confidence_thresholds_stay_between_zero_and_one(source):
    refuses(source, "between 0 and 1")


def test_sort_descending_keeps_equal_elements_in_their_written_order():
    src = """
let rows = [{n: 1, k: "a"}, {n: 1, k: "b"}, {n: 2, k: "c"}]
rows.sort(by: fn(r) => r.n, desc: true).map(fn(r) => r.k)
"""
    assert bare(src) == ["c", "a", "b"]


def test_sort_descending_works_on_every_ordered_kind():
    assert bare('["a", "c", "b"].sort(desc: true)') == ["c", "b", "a"]
    assert bare("[5s, 90s, 30s].sort(desc: true)") == [
        Duration(90.0),
        Duration(30.0),
        Duration(5.0),
    ]


def test_sum_by_adds_a_number_off_each_element():
    assert bare("[{n: 1}, {n: 2.5}].sum_by(fn(r) => r.n)") == 3.5
    assert bare("[].sum_by(fn(r) => r.n)") == 0.0


def test_count_matches_counts_without_building_the_list():
    assert bare('"a1b22".count_matches("[0-9]+")') == 2.0
    assert bare('"abc".count_matches("[0-9]")') == 0.0
    refuses('"a".count_matches("(")', "bad pattern")


def test_find_all_answers_with_whole_matches_even_when_the_pattern_captures():
    assert bare('"a1b2".find_all("([a-z])([0-9])")') == ["a1", "b2"]


def test_json_kind_tells_a_bool_from_the_number_python_calls_it():
    assert bare('json_kind(json_text("true"))') == "bool"
    assert bare('json_kind(json_text("1"))') == "number"
    assert bare('json_kind(json_text("null"))') == "null"
    assert bare('json_kind(json_text("[]"))') == "array"
    assert bare('json_kind(json_text("{}"))') == "object"
    assert bare('json_kind(json_text("\\"s\\""))') == "string"


def test_json_items_wants_an_array():
    assert bare('json_items(json_text("[1, 2]")).map(fn(j) => json_kind(j))') == [
        "number",
        "number",
    ]
    refuses('json_items(json_text("{}"))', "json_items wants a Json array")


def test_a_tuple_compares_position_by_position():
    assert bare("(1, 2) < (1, 3)") is True
    assert bare("(2, 0) > (1, 9)") is True
    assert bare("(1, 2) == (1, 2)") is True
    assert bare('("a", 1) < ("a", 2)') is True


def test_a_tuple_holding_a_bool_never_equals_the_number_beside_it():
    assert bare("(true, 1) == (1, 1)") is False


def test_a_tuple_of_durations_orders_by_length():
    assert bare("[(90s, 1), (5s, 2)].sort()") == [
        (Duration(5.0), 2.0),
        (Duration(90.0), 1.0),
    ]


def test_destructuring_refuses_a_tuple_of_the_wrong_width():
    refuses("let (a, b) = (1, 2, 3)", r"cannot destructure \(1, 2, 3\) as a tuple")
    refuses("let (a, b) = 5", "cannot destructure 5 as a tuple")


def test_a_tuple_pattern_matches_by_width_and_by_position():
    arms = 'match {} {{\n  (1, n) => n\n  _ => 0\n}}'
    assert bare(arms.format("(1, 2)")) == 2.0
    assert bare(arms.format("(9, 2)")) == 0.0
    assert bare(arms.format("5")) == 0.0


def test_a_slice_clamps_where_a_single_index_refuses():
    assert bare('"hello"[9:]') == ""
    assert bare('"hello"[1:99]') == "ello"
    assert bare('"hello"[3:1]') == ""
    assert bare("[1, 2, 3][9:]") == []
    assert bare("[1, 2, 3][-9:]") == [1.0, 2.0, 3.0]
    refuses('"hello"[0.5:]', "a slice bound must be a whole number")
    refuses('"hello"[:1.5]', "a slice bound must be a whole number")


# a dot that falls back to a function in scope


def test_a_dot_reaches_a_function_in_scope():
    assert bare("fn twice(n: num) -> num {\n  return n * 2\n}\n(3).twice()") == 6.0
    assert bare("[3, 1, 2].len()") == 3.0


def test_a_method_beats_a_function_of_the_same_name():
    src = 'fn sort(xs: num[]) -> str {\n  return "free"\n}\n'
    assert bare(src + "[2, 1].sort()") == [1.0, 2.0]
    assert bare(src + "[2, 1] |> sort()") == "free"


def test_a_module_reaches_a_function_in_scope():
    assert bare(
        'use "std"\nfn twice(m: any) -> num {\n  return 2\n}\nstd.twice()'
    ) == 2.0


def test_a_binding_that_is_not_callable_keeps_the_method_message():
    refuses("let total = 3\n[1, 2].total()", "has no method 'total'")
    refuses('let vendor = 1\n{a: 1}.vendor()', "record has no 'vendor'")


def test_a_binding_holding_nil_is_a_binding():
    """find returns a sentinel, not None, so nil is told apart from
    nothing at all."""
    env = Env()
    env.declare("here", None)
    assert env.find("here") is None
    assert env.find("gone") is not None
    with pytest.raises(MontyError, match="unknown name 'gone'"):
        env.get("gone", 1)
    refuses("let f = null()\n[1, 2].f()", "has no method 'f'")
