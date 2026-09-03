"""match: refutable patterns, guards, narrowing and exhaustiveness."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.parser import parse


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


def ok(src: str):
    assert errors(src) == []


# runtime semantics


def test_first_matching_arm_wins(run):
    assert run('match 3 { x if x > 2 => "guard"\n3 => "literal"\n_ => "rest" }') == "guard"


def test_literal_and_wildcard_patterns(run):
    src = 'fn word(n: num) -> str { return match n { 0 => "zero"\n1 => "one"\n_ => "lots" } }\n'
    assert run(src + "word(1)") == "one"
    assert run(src + "word(9)") == "lots"


def test_record_patterns_with_guards(run):
    src = (
        "fn route(r: {vendor: str, total: num}) -> str {\n"
        '  return match r {\n'
        '    {vendor: "ACME", total: t} if t > 10000 => "acme-large"\n'
        '    {vendor: "ACME"} => "acme"\n'
        '    _ => "auto"\n'
        "  }\n"
        "}\n"
    )
    assert run(src + 'route({vendor: "ACME", total: 20000})') == "acme-large"
    assert run(src + 'route({vendor: "ACME", total: 5})') == "acme"
    assert run(src + 'route({vendor: "Bob", total: 5})') == "auto"


def test_list_patterns_and_rest(run):
    src = (
        "fn shape(xs: num[]) -> str {\n"
        "  return match xs {\n"
        '    [] => "none"\n'
        '    [only] => "just ${only}"\n'
        '    [first, ...rest] => "${first} then ${len(rest)}"\n'
        "  }\n"
        "}\n"
    )
    assert run(src + "shape([])") == "none"
    assert run(src + "shape([7])") == "just 7"
    assert run(src + "shape([1, 2, 3])") == "1 then 2"


def test_or_patterns_share_bindings(run):
    assert run('match 2 { 1 or 2 or 3 => "small"\n_ => "big" }') == "small"


def test_missing_arm_narrows_the_rest(run):
    src = "fn f(t: num?) -> num { return match t { missing => 0\nx => x + 1 } }\n"
    assert run(src + "f(missing)") == 0
    assert run(src + "f(4)") == 5


def test_block_arms_return_their_trailing_expression(run):
    assert run('match 1 { _ => {\nlet x = 2\nx * 3\n} }') == 6


def test_match_is_an_expression(run):
    assert run('let label = match true { true => "yes"\nfalse => "no" }\nlabel') == "yes"


def test_nested_patterns(run):
    src = (
        "let order = {id: 1, items: [{qty: 2}]}\n"
        "match order {\n"
        "  {items: []} => 0\n"
        "  {items: [{qty: q}, ...more]} => q\n"
        "}"
    )
    assert run(src) == 2


# checking


def test_match_must_be_exhaustive():
    assert "match does not cover false" in errors(
        "fn f(b: bool) -> num { return match b { true => 1 } }"
    )[0]
    assert "match does not cover missing" in errors(
        "fn f(t: num?) -> num { return match t { x if x == missing => 0\n_ if true => 1 } }"
    )[0]
    ok("fn f(b: bool) -> num { return match b { true => 1\nfalse => 0 } }")


def test_literal_unions_can_be_exhausted():
    ok(
        'type C = "USD" or "AUD"\n'
        'fn f(c: C) -> num { return match c { "USD" => 1\n"AUD" => 2 } }'
    )
    assert 'match does not cover "AUD"' in errors(
        'type C = "USD" or "AUD"\n'
        'fn f(c: C) -> num { return match c { "USD" => 1 } }'
    )[0]


def test_unreachable_arms_are_errors():
    assert "unreachable" in errors(
        "fn f(t: num?) -> num { return match t { missing => 0\nx => x\n5 => 9 } }"
    )[0]


def test_field_narrowing_through_missing():
    ok(
        "fn f(r: {tax: num?, total: num}) -> num {\n"
        "  return match r { {tax: missing} => 0\n{tax: t} => t }\n"
        "}"
    )


def test_match_on_a_distribution_needs_collapse():
    assert "confidence level" in errors(
        "let d = gauss(0, 1)\nmatch d { _ => 0 }"
    )[0]


def test_or_pattern_sides_must_bind_alike():
    assert "same names" in errors(
        "fn f(xs: num[]) -> num { return match xs { [a] or [] => 1\n_ => 0 } }"
    )[0]


def test_guards_must_be_bool():
    assert "condition" in errors("match 1 { x if x + 1 => 0\n_ => 1 }")[0]


def test_arm_types_must_agree():
    assert "match arms disagree" in errors('match 1 { 1 => "one"\n_ => 2 }')[0]


def test_refutable_patterns_stay_out_of_let(run):
    with pytest.raises(MontyError, match="literals only match in a match"):
        run("let [a, 2] = [1, 2]")


def test_a_literal_that_can_never_match_is_an_error():
    assert "can never match" in errors(
        'type C = "USD" or "AUD"\nfn f(c: C) -> num { return match c { "EUR" => 1\n_ => 0 } }'
    )[0]


# formatting


def test_match_formats_aligned_and_idempotent():
    source = (
        'let k = match n {\n'
        '  1      => "one"\n'
        '  2 or 3 => "couple"\n'
        '  _      => {\n'
        '    print("hi")\n'
        '    "many"\n'
        '  }\n'
        '}\n'
    )
    assert format_source(source) == source
    assert format_source(format_source(source)) == format_source(source)
