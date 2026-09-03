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


def test_a_value_returning_function_cannot_fall_through():
    src = "fn f(x: bool) -> num {\n  if x {\n    return 1\n  }\n}"
    assert errors(src) == ["function 'f' can finish without returning num"]


def test_an_exhaustive_match_whose_arms_return_cannot_fall_through():
    src = """fn f(x: bool) -> num {
  match x {
    true => { return 1 }
    false => { return 0 }
  }
}
"""
    ok(src)


def test_an_inferred_value_returning_function_cannot_fall_through():
    src = "fn f(x: bool) {\n  if x {\n    return 1\n  }\n}"
    assert errors(src) == ["function 'f' can finish without returning num"]


def test_an_anonymous_value_returning_function_cannot_fall_through():
    src = "let f = fn(x: bool) {\n  if x {\n    return 1\n  }\n}"
    assert errors(src) == ["function can finish without returning num"]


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


def test_a_base_value_cannot_bypass_a_refinement():
    src = """type Positive = num where it > 0
let n: num = -2
fn take(x: Positive) -> num { return x }
take(n)
"""
    assert errors(src) == ["argument wants Positive, got num"]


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
    ok("fn f(r: {a: num}?) -> num {\n  return match r {\n    {a} => a\n    _ => 0\n  }\n}")


def test_a_list_pattern_narrows_an_optional_subject():
    ok("fn f(xs: num[]?) -> num {\n  return match xs {\n    [a] => a\n    _ => 0\n  }\n}")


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


# list methods

def test_sort_by_a_key_infers_the_element_type_from_the_list():
    src = """
type Order = {id: str, total: num}
let orders: Order[] = [{id: "a", total: 1}]
let sorted = orders.sort(by: fn(o: Order) => o.total)
"""
    assert top_type(src, "sorted") == "{id: str, total: num}[]"


def test_sort_by_a_key_with_no_order():
    src = """
let rows = [{flag: true}]
rows.sort(by: fn(r: {flag: bool}) => r.flag)
"""
    assert errors(src) == ["sort's by returns bool, which has no order"]


def test_an_end_of_a_list_may_not_be_there():
    assert top_type("let xs = [1, 2]\nlet head = xs.first()", "head") == "num?"
    assert top_type("let xs = [1, 2]\nlet tail = xs.last()", "tail") == "num?"
    hit = 'let xs = ["a"]\nlet hit = xs.find(fn(s: str) => s == "a")'
    assert top_type(hit, "hit") == "str?"
    assert top_type("let xs = [1]\nlet at = xs.index_of(1)", "at") == "num?"


def test_the_extremes_of_a_list_may_not_be_there():
    assert top_type("let xs = [3s]\nlet low = xs.min()", "low") == "dur?"
    assert errors("let xs = [{a: 1}]\nxs.max()") == ["cannot take the max of {a: num}[]"]


def test_flat_map_takes_its_type_from_what_the_function_returns():
    src = 'let xs = [1, 2]\nlet out = xs.flat_map(fn(n: num) => ["${n}"])'
    assert top_type(src, "out") == "str[]"


def test_flattening_one_level():
    assert top_type("let xs = [[1], [2]]\nlet flat = xs.flatten()", "flat") == "num[]"
    assert top_type("let xs = [[[1]]]\nlet flat = xs.flatten()", "flat") == "num[][]"


def test_only_numbers_add_up():
    assert top_type("let xs = [1, 2]\nlet total = xs.sum()", "total") == "num"
    assert errors('let xs = ["a"]\nxs.sum()') == ["sum wants num[], got str[]"]


def test_compact_drops_the_optional_from_the_element_type():
    src = 'let hits = ["a"].map(fn(s: str) -> str? => s)\nlet out = hits.compact()'
    assert top_type(src, "out") == "str[]"


def test_compact_on_a_list_that_holds_nothing_optional():
    assert errors("[1, 2].compact()") == ["cannot compact num[], none of it can be missing"]


def test_windows_and_pairs_nest_the_element_type_one_deeper():
    assert top_type("let xs = [1]\nlet w = xs.windows(2)", "w") == "num[][]"
    assert top_type('let xs = ["a"]\nlet p = xs.pairs()', "p") == "str[][]"
    assert top_type("let xs = [1]\nlet s = xs.stride(2)", "s") == "num[]"


def test_unique_by_a_key_keeps_the_element_type():
    src = """
type Order = {id: str, total: num}
let orders: Order[] = [{id: "a", total: 1}]
let out = orders.unique(by: fn(o: Order) => o.total)
"""
    assert top_type(src, "out") == "{id: str, total: num}[]"


def test_unique_by_a_key_with_no_order_is_still_fine():
    # Grouping asks whether two keys are equal, never which comes first, so
    # a key that sorting would refuse is welcome here.
    ok("let rows = [{flag: true}]\nrows.unique(by: fn(r: {flag: bool}) => r.flag)")
    ok("let rows = [{flag: true}]\nrows.chunk(by: fn(r: {flag: bool}) => r.flag)")


def test_chunk_wants_a_size_or_a_key_and_not_both():
    both = "[1].chunk(2, by: fn(n: num) => n)"
    assert errors(both) == ["chunk wants a size or a by, and not both"]
    assert errors("[1].chunk()") == ["chunk wants a size or a by, and not both"]


def test_chunk_by_a_key_nests_the_element_type():
    src = "let xs = [1, 2]\nlet out = xs.chunk(by: fn(n: num) => n)"
    assert top_type(src, "out") == "num[][]"


def test_range_takes_a_step():
    ok("range(10)")
    ok("range(0, 10)")
    ok("range(0, 10, 2)")
    assert errors("range(0, 10, 2, 3)") == ["range wants one to three numbers"]
    assert errors('range("a")') == ["range wants one to three numbers"]


def test_sort_desc_keeps_the_element_type():
    assert top_type("let xs = [3, 1]\nlet out = xs.sort(desc: true)", "out") == "num[]"
    src = 'let xs = ["b"]\nlet out = xs.sort(by: fn(s: str) => len(s), desc: true)'
    assert top_type(src, "out") == "str[]"


def test_sort_refuses_a_positional_argument_and_an_unknown_name():
    assert errors("[1].sort(1)") == ["sort takes no positional arguments"]
    assert errors("[1].sort(reverse: true)") == ["sort takes by: and desc:"]
    assert errors("[1].sort(desc: 1)") == ["sort's desc wants bool, got num"]


def test_sum_by_reads_a_number_off_each_element():
    src = """
type Order = {id: str, total: num}
let orders: Order[] = [{id: "a", total: 1}]
let out = orders.sum_by(fn(o: Order) => o.total)
"""
    assert top_type(src, "out") == "num"
    assert errors("[1].sum_by()") == ["sum_by wants one key function"]


def test_count_matches_counts_rather_than_collecting():
    assert top_type('let n = "a1".count_matches("[0-9]")', "n") == "num"
    assert top_type('let xs = "a1".find_all("[0-9]")', "xs") == "str[]"


def test_json_kind_and_json_items_open_data_of_unknown_shape():
    assert top_type('let k = json_kind(json_text("1"))', "k") == "str"
    assert top_type('let xs = json_items(json_text("[]"))', "xs") == "Json[]"


def test_a_departing_branch_leaves_its_narrowing_behind():
    ok('fn f(s: str?) -> num {\n  if s == missing {\n    return 0\n  }\n  return len(s)\n}')
    ok('fn f(s: str?) -> num {\n  if s == missing {\n    fail("no")\n  }\n  return len(s)\n}')
    ok('let m: Map[num, str] = Map()\nfor k in [1] {\n'
       '  let s = m.get(k)\n  if s == missing {\n    continue\n  }\n  print(len(s))\n}')


def test_a_branch_that_returns_on_both_sides_narrows_neither():
    src = ('fn f(s: str?) -> num {\n'
           '  if s == missing {\n    return 0\n  } else {\n    return 1\n  }\n}')
    ok(src)


# tuples

def test_a_tuple_holds_a_type_per_position():
    assert top_type("let p = (3, -1)", "p") == "(num, num)"
    assert top_type('let m = ("a", 2s, true)', "m") == "(str, dur, bool)"
    assert top_type("let n = ((1, 2), 3)", "n") == "((num, num), num)"
    # A comma is the whole difference, so a bracketed expression is not one.
    assert top_type("let g = (3)", "g") == "num"


def test_a_tuple_position_must_be_written_out():
    assert top_type("let p = (3, \"a\")\nlet s = p[1]", "s") == "str"
    assert errors('let p = (3, "a")\nprint(p[2])') == ["(num, str) has no position 2"]
    assert errors('let p = (3, "a")\nlet i = 0\nprint(p[i])') == [
        "a tuple position must be a whole number written out"
    ]


def test_a_tuple_is_ordered_when_every_position_is():
    ok("print((1, 2) < (1, 3))")
    ok("let s: Set[(num, str)] = Set()")
    ok("let m: Map[(num, num), str] = Map()")
    assert errors("print(({a: 1}, 2) < ({a: 1}, 3))") == [
        "({a: num}, num) has no order, so it cannot be compared"
    ]


def test_a_tuple_pattern_names_every_position():
    assert top_type('let p = (3, "a")\nlet (x, y) = p', "y") == "str"
    assert errors('let p = (3, "a")\nlet (x, y, z) = p') == [
        "(num, str) has 2 positions and the pattern names 3"
    ]
    assert errors("let (x, y) = 5") == ["cannot destructure num as a tuple"]


def test_a_tuple_match_covers_by_position():
    ok('let p = (1, 2)\nprint(match p {\n  (0, _) => "a"\n  (_, _) => "b"\n})')
    assert errors('let p = (1, 2)\nprint(match p {\n  (0, _) => "a"\n})') == [
        "match does not cover (1, _)"
    ]


# a dot that falls back to a function in scope


def test_a_dot_reaches_a_function_in_scope():
    assert top_type(
        "fn twice(n: num) -> num {\n  return n * 2\n}\nlet a = (3).twice()", "a"
    ) == "num"
    assert top_type("let a = [1, 2].len()", "a") == "num"


def test_a_method_beats_a_function_of_the_same_name():
    src = 'fn sort(xs: num[]) -> str {\n  return "free"\n}\nlet a = [2, 1].sort()'
    assert top_type(src, "a") == "num[]"
    assert top_type(src.replace("[2, 1].sort()", "[2, 1] |> sort()"), "a") == "str"


def test_a_local_shadows_a_builtin_after_a_dot():
    assert errors("let len = 3\nprint([1, 2].len())") == ["num[] has no method 'len'"]


def test_a_binding_that_is_not_callable_keeps_the_method_message():
    assert errors("let total = 3\nprint([1, 2].total())") == [
        "num[] has no method 'total'"
    ]


def test_a_dot_onto_nothing_says_what_it_always_said():
    assert errors("print([1, 2].nope())") == ["num[] has no method 'nope'"]


def test_the_receiver_counts_in_the_arity_message():
    assert errors(
        "fn twice(n: num) -> num {\n  return n * 2\n}\nprint((3).twice(1, 2))"
    ) == [
        (
            "this function wants at most 1 arguments, got 3,"
            " counting the value before the dot"
        )
    ]


def test_a_generic_function_reached_by_a_dot_instantiates():
    src = (
        "fn only[T](xs: T[]) -> T? {\n  return xs.first()\n}\n"
        'let a = ["x"].only()'
    )
    assert top_type(src, "a") == "str?"


def test_a_receiver_keeps_its_literal_type():
    """Widening the receiver before the parameter check would refuse a
    call that the literal union accepts."""
    src = (
        'type Side = "left" or "right"\n'
        'fn describe(s: Side) -> str {\n  return "a side"\n}\n'
        'let a = "left".describe()'
    )
    assert top_type(src, "a") == "str"
    assert errors('type Side = "left" or "right"\n'
                  'fn describe(s: Side) -> str {\n  return "a side"\n}\n'
                  'let a = "up".describe()') == [
        'argument wants Side: "up" is not "left" or "right"'
    ]


def test_a_record_field_beats_a_function_in_scope():
    src = (
        'fn tag(r: {name: str}) -> str {\n  return "scope"\n}\n'
        'let r = {name: "a", tag: fn() -> str { return "field" }}\n'
        "let a = r.tag()"
    )
    assert top_type(src, "a") == "str"
    assert errors(src) == []
