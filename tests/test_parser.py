"""The parser on its own, one rule at a time.

Most of the grammar is exercised through whole programs elsewhere. What
is not, and what this file is for, are the refusals: the places where a
shape is syntactically reachable and the parser turns it down. Those are
the branches a restructuring is most likely to drop.
"""

from dataclasses import fields, is_dataclass, replace

import pytest

from monty import ast as A
from monty import types as T
from monty.errors import MontyError
from monty.parser import parse


def one(src: str):
    """The only statement of a one-statement program."""
    stmts = parse(src)
    assert len(stmts) == 1, stmts
    return stmts[0]


def refuses_to_parse(src: str, message: str):
    with pytest.raises(MontyError, match=message):
        parse(src)


# top level only


def test_a_hook_below_the_top_level_is_refused():
    refuses_to_parse("fn f() {\n  before {\n    1\n  }\n}", "'before' belongs at the top level")
    refuses_to_parse("fn f() {\n  after {\n    1\n  }\n}", "'after' belongs at the top level")


def test_a_hook_at_the_top_level_parses():
    assert isinstance(one("before {\n  1\n}"), A.Hook)


def test_a_foreign_block_below_the_top_level_is_refused():
    refuses_to_parse('fn f() {\n  foreign "c" {\n  }\n}', "belongs at the top level")


def test_a_native_declaration_below_the_top_level_is_refused():
    refuses_to_parse("fn f() {\n  native type Db\n}", "belongs at the top level")


def test_a_use_below_the_top_level_is_refused():
    refuses_to_parse('fn f() {\n  use "packages/x"\n}', "belongs at the top level")


def test_a_test_below_the_top_level_is_refused():
    refuses_to_parse('fn f() {\n  test "inner" {\n  }\n}', "belongs at the top level")


# foreign blocks


def test_a_foreign_block_wants_its_library_in_quotes():
    refuses_to_parse("foreign c {\n}", "names its library plainly")


def test_a_foreign_block_that_never_closes_is_refused():
    refuses_to_parse('foreign "c" {\n  fn f()', "unterminated foreign block")


def test_a_c_struct_is_not_declared_with_type():
    refuses_to_parse('foreign "c" {\n  type Stat = num\n}', "declared with 'struct'")


def test_a_foreign_block_holds_only_structs_and_fns():
    refuses_to_parse('foreign "c" {\n  let x = 1\n}', "holds struct and fn declarations")


def test_a_foreign_fn_without_an_arrow_returns_nil():
    decls = one('foreign "c" {\n  fn puts(s: str)\n}').decls
    assert decls[0].ret == "nil"


def test_a_callback_parameter_takes_several_types():
    decl = one('foreign "c" {\n  fn walk(cb: fn(ptr, num) -> num)\n}').decls[0]
    assert decl.params[0][1].params == ("ptr", "num")


def test_a_callback_without_an_arrow_returns_nil():
    decl = one('foreign "c" {\n  fn each(cb: fn(ptr))\n}').decls[0]
    assert decl.params[0][1].ret == "nil"


def test_a_foreign_parameter_may_be_a_bare_type():
    decl = one('foreign "c" {\n  fn close(ptr)\n}').decls[0]
    assert decl.params == [("", "ptr")]


# native declarations


def test_a_native_fn_without_an_arrow_has_no_return_annotation():
    assert one("native fn touch(path: str)").ret_ann is None


def test_native_declares_a_type_or_a_function():
    refuses_to_parse("native let x = 1", "declares a type or a function")


# loops and jumps


def test_break_outside_a_loop_is_refused():
    refuses_to_parse("break", "break belongs inside a loop")


def test_break_inside_a_loop_parses():
    assert isinstance(one("while true {\n  break\n}").body[0], A.Break)


def test_a_for_loop_wants_in():
    refuses_to_parse("for x [1] {\n}", "expected 'in' in for loop")


def test_yield_wants_a_value():
    refuses_to_parse("fn f() {\n  yield\n}", "yield wants a value")


def test_return_without_a_value_is_allowed():
    assert one("fn f() {\n  return\n}").body[0].value is None


# tests


def test_a_test_wants_a_name_in_quotes():
    refuses_to_parse("test works {\n}", "wants a plain name")


def test_a_parameterized_test_wants_in():
    refuses_to_parse('test "cases" for case [1] {\n}', "expected 'in' after a test's case")


def test_a_parameterized_test_may_destructure_its_case():
    node = one('test "cases" for {a} in rows {\n}')
    assert isinstance(node.target, A.PRecord)


# patterns


def test_a_duration_literal_matches():
    arm = one("match d {\n  3s => 1\n}").expr.arms[0]
    assert (arm.pattern.value, arm.pattern.kind) == (3.0, "dur")


def test_a_negative_literal_matches():
    nums = one("match x {\n  -1 => 1\n}").expr.arms[0].pattern
    durs = one("match d {\n  -3s => 1\n}").expr.arms[0].pattern
    assert (nums.value, nums.kind) == (-1.0, "num")
    assert (durs.value, durs.kind) == (-3.0, "dur")


def test_a_literal_outside_a_match_cannot_bind():
    refuses_to_parse("let [1] = xs", "literals only match in a match")
    refuses_to_parse("let {a: true} = r", "literals only match in a match")


def test_the_rest_of_a_pattern_comes_last():
    refuses_to_parse("let {...rest, a} = r", "gathers the rest, so it comes last")
    refuses_to_parse("let [...rest, a] = xs", "gathers the rest, so it comes last")


def test_an_empty_pattern_binds_nothing():
    refuses_to_parse("let {} = r", "an empty record pattern binds nothing")
    refuses_to_parse("let [] = xs", "an empty list pattern binds nothing")


def test_an_empty_list_pattern_matches_an_empty_list():
    """Refutably it is the useful case: [] is how you name the empty list."""
    assert one("match xs {\n  [] => 1\n}").expr.arms[0].pattern.items == []


def test_something_that_is_not_a_pattern_at_all():
    refuses_to_parse("let [+] = xs", "expected a pattern")
    refuses_to_parse("match x {\n  let => 1\n}", "expected a pattern")


def test_an_or_pattern_collects_its_options():
    arm = one('match x {\n  1 or 2 or 3 => "small"\n}').expr.arms[0]
    assert len(arm.pattern.options) == 3


# types


def test_an_empty_type_parameter_list_is_refused():
    refuses_to_parse("fn f[]() {\n}", "an empty type parameter list")


def test_an_or_union_takes_literals_only():
    refuses_to_parse('type X = "a" or num', "only literal types can form an 'or' union")


def test_an_or_union_holds_one_kind_of_literal():
    refuses_to_parse('type X = "a" or 1', "must mix one kind of literal")


def test_a_union_of_numbers_parses():
    assert one("type N = 1 or 2").type == T.UnionT((T.lit(1.0), T.lit(2.0)))


def test_a_union_of_bools_parses():
    assert one("type B = true or false").type == T.UnionT((T.lit(True), T.lit(False)))


def test_a_membership_type_starts_from_a_primitive():
    refuses_to_parse('type X = {a: num} in ["a"]', "membership type starts from num, str or bool")


def test_a_membership_type_wants_a_value():
    refuses_to_parse("type X = num in []", "wants at least one value")


def test_a_membership_type_lists_literals():
    refuses_to_parse("type X = num in [f()]", "lists literal values")


def test_a_membership_type_agrees_with_its_base():
    refuses_to_parse('type X = num in [1, "a"]', "is not a num")


def test_a_membership_type_of_bools_parses():
    assert one("type B = bool in [true, false]").type == T.UnionT((T.lit(True), T.lit(False)))


def test_where_constrains_a_primitive_or_a_list():
    refuses_to_parse("type X = {a: num} where it.a > 0", "where constrains num, str, bool, dur or a list")


def test_a_parenthesised_type_is_its_inner_type():
    assert one("let x: (num) = 1").ann == T.NUM


def test_something_that_is_not_a_type_at_all():
    refuses_to_parse("let x: = 1", "expected a type")


def test_a_field_default_may_be_negative():
    assert one("type X = {a: num = -1}").type.defaults == (("a", -1.0),)


def test_a_field_default_may_be_a_plain_number():
    assert one("type X = {a: num = 2}").type.defaults == (("a", 2.0),)


def test_a_field_default_may_be_a_duration():
    from monty.values import Duration

    assert one("type X = {a: dur = 3s}").type.defaults == (("a", Duration(3.0)),)


def test_a_field_default_may_be_a_bool():
    assert one("type X = {a: bool = true}").type.defaults == (("a", True),)


def test_a_field_default_must_be_a_literal():
    refuses_to_parse("type X = {a: num = f()}", "must be a literal")


def test_a_negated_default_must_be_a_number():
    refuses_to_parse("type X = {a: bool = -true}", "must be a literal")


def test_an_optional_field_cannot_also_be_defaulted():
    refuses_to_parse("type X = {a: num? = 1}", "cannot be both optional and defaulted")


# expressions


def test_a_confidence_that_is_not_a_list_type_stays_an_operator():
    node = one("p @ cutoff").expr
    assert isinstance(node, A.Binary) and node.op == "@"


def test_a_confidence_whose_type_does_not_parse_stays_an_operator():
    node = one('p @ {"a": 1}').expr
    assert isinstance(node, A.Binary) and node.op == "@"


def test_at_takes_a_confidence_and_never_a_type():
    with pytest.raises(MontyError):
        one("rows @ Order[]")


def test_a_positional_argument_cannot_follow_a_named_one():
    refuses_to_parse("f(a: 1, 2)", "positional argument after a named one")


@pytest.mark.parametrize(
    "source",
    [
        "f(1 2)",
        "[1 2]",
        "{a: 1 b: 2}",
        "fn f(a: num b: num) { }",
        "let [a b] = xs",
        "type Pair = {left: num right: num}",
    ],
)
def test_comma_separated_forms_require_the_comma(source):
    refuses_to_parse(source, "expected ','")


def test_an_interpolation_holds_one_expression():
    refuses_to_parse('"${1 2}"', r"in \$\{\} interpolation")


def test_to_does_not_chain():
    refuses_to_parse("1 to 2 to 3", "'to' does not chain")


def test_a_keyword_is_not_an_expression():
    refuses_to_parse("let x = else", "unexpected keyword 'else'")


def test_a_stray_operator_is_not_an_expression():
    refuses_to_parse("let x = ,", "unexpected token ','")


def test_a_hash_after_code_is_a_remark_not_a_doc_comment():
    assert one("let x = 1 ## not a doc comment").name == "x"


def test_an_expression_that_runs_off_the_end():
    refuses_to_parse("let x = 1 +", "unexpected end of file")


# doc comments


def test_a_doc_comment_sits_on_a_declaration():
    refuses_to_parse("## a remark\n1 + 1", "sits on a let, fn or type declaration")


def test_a_doc_comment_joins_its_lines():
    assert one("## one\n## two\nlet x = 1").doc == "one\ntwo"


# blocks


def test_an_unterminated_block_is_refused():
    refuses_to_parse("fn f() {\n  1", "unterminated block")


def test_a_missing_operator_at_the_end_of_the_file_says_so():
    refuses_to_parse("fn f()", "expected '{' before the end of the file")


def test_a_match_wants_an_arm():
    refuses_to_parse("match x {\n}", "match wants at least one arm")


# the pipe


def unplaced(node):
    """A node with every line and col set to zero, so two trees written
    differently can be compared on shape alone."""
    if isinstance(node, list):
        return [unplaced(item) for item in node]
    if isinstance(node, tuple):
        return tuple(unplaced(item) for item in node)
    if not is_dataclass(node):
        return node
    return replace(
        node,
        **{f.name: unplaced(getattr(node, f.name)) for f in fields(node) if f.name not in ("line", "col")},
        line=0,
        col=0,
    )


def test_a_pipe_splices_the_subject_into_the_first_slot():
    piped = one("x |> f(a)").expr
    plain = one("f(x, a)").expr
    assert piped.piped is A.Pipe.CALL and not plain.piped
    assert unplaced(replace(piped, piped=A.Pipe.NONE)) == unplaced(plain)


def test_a_pipe_without_brackets_still_calls():
    node = one("x |> f").expr
    assert isinstance(node, A.Call)
    assert node.piped is A.Pipe.BARE
    assert node.fn.ident == "f"
    assert [a.ident for a in node.args] == ["x"]


def test_a_dotted_pipe_target_is_a_method_on_the_path():
    node = one("x |> std.collect()").expr
    assert isinstance(node, A.Method)
    assert node.name == "collect"
    assert node.obj.ident == "std"
    assert [a.ident for a in node.args] == ["x"]


def test_a_pipe_chains_left_to_right():
    outer = one("x |> f() |> g()").expr
    assert outer.fn.ident == "g"
    assert outer.args[0].fn.ident == "f"
    assert outer.args[0].args[0].ident == "x"


def test_a_pipe_binds_tighter_than_any_binary_operator():
    node = one("a + b |> f()").expr
    assert isinstance(node, A.Binary) and node.op == "+"
    assert node.right.fn.ident == "f"


def test_a_pipe_takes_its_position_from_the_target():
    node = one("x\n  |> f()").expr
    assert node.line == 2


def test_a_pipe_wants_a_name_after_it():
    refuses_to_parse("x |> 3", "a function name after '|>'")
