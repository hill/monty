"""String interpolation, anonymous fn expressions and reduce."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.parser import parse


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


# string interpolation


def test_interpolation(run):
    assert run('let name = "Ada"\n"hi ${name}, ${1 + 2}"') == "hi Ada, 3"


def test_strings_insert_raw_other_values_canonical(run):
    assert run('"${[1, 2]} and ${true} and ${missing}"') == "[1, 2] and true and missing"


def test_a_bare_dollar_and_braces_stay_literal(run):
    assert run('"cost $5k {not an expr} ${1}"') == "cost $5k {not an expr} 1"


def test_an_escaped_dollar_stays_text(run):
    assert run(r'"\${1 + 1}"') == "${1 + 1}"


def test_escapes_and_nested_strings(run):
    assert run('"a\\n${"b" + "c"}"') == "a\nbc"


def test_a_nested_template_interpolates(run):
    assert run('let x = 7\n"outer ${"inner ${x}"}"') == "outer inner 7"


def test_nested_record_literal(run):
    assert run('"${ {a: 1}.a }"') == "1"


def test_empty_interpolation_is_an_error():
    with pytest.raises(MontyError, match="empty"):
        parse('"${}"')


def test_unterminated_interpolation():
    with pytest.raises(MontyError, match="unterminated"):
        parse('"${1 + ')


def test_the_f_prefix_is_taught_away():
    with pytest.raises(MontyError, match="f prefix is gone"):
        parse('f"hi {name}"')


def test_template_type_is_str():
    assert errors('let s: str = "${1}"') == []


def test_template_checks_inner_expressions():
    assert "unknown name" in errors('"${nope}"')[0]


def test_templates_format_canonically():
    src = 'let s = "hi ${name}, {lit} total ${r.total * 2}"\n'
    pre = "let name = \"x\"\nlet r = {total: 1}\n"
    assert format_source(pre + src) == pre + src


def test_a_literal_dollar_brace_round_trips_the_formatter():
    src = 'let s = "keep \\${this} text"\n'
    assert format_source(src) == src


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


# the string method surface


def test_starts_with_and_ends_with(run):
    assert run('"http://x".starts_with("http")') is True
    assert run('"http://x".starts_with("https")') is False
    assert run('"notes.mt".ends_with(".mt")') is True
    assert run('"notes.mt".ends_with(".py")') is False
    assert run('"abc".starts_with("")') is True
    assert run('"abc".ends_with("")') is True
    assert run('"".starts_with("a")') is False
    assert run('"ab".starts_with("abc")') is False
    assert run('"héllo".starts_with("hé")') is True
    assert run('"x🎉".ends_with("🎉")') is True


def test_index_of_positions_are_characters(run, MISSING=None):
    from monty.values import MISSING

    assert run('"a,b,c".index_of(",")') == 1.0
    assert run('"abc".index_of("a")') == 0.0
    assert run('"abc".index_of("z")') is MISSING
    assert run('"abc".index_of("z") ?? -1') == -1.0
    assert run('"abc".index_of("")') == 0.0
    # Characters, not bytes: the emoji counts as one.
    assert run('"🎉x".index_of("x")') == 1.0
    assert run('let hit: num? = "ab".index_of("b")\nhit ?? -1') == 1.0


def test_index_of_finds_the_first_occurrence(run):
    assert run('"a:b:c".index_of(":")') == 1.0
    src = 'let line = "Host: example.org"\nlet at = line.index_of(":") ?? -1\nline[at + 2:]'
    assert run(src) == "example.org"


def test_repeat(run):
    assert run('"-".repeat(5)') == "-----"
    assert run('"ab".repeat(3)') == "ababab"
    assert run('"x".repeat(0)') == ""
    assert run('"".repeat(9)') == ""
    assert run('"  ".repeat(2) + "end"') == "    end"


def test_repeat_refuses_broken_counts(run):
    with pytest.raises(MontyError, match="whole number of copies"):
        run('"x".repeat(1.5)')
    with pytest.raises(MontyError, match="whole number of copies"):
        run('"x".repeat(-1)')


def test_padding(run):
    assert run('"7".pad_start(3)') == "  7"
    assert run('"7".pad_start(3, "0")') == "007"
    assert run('"ab".pad_end(4, ".")') == "ab.."
    assert run('"ab".pad_end(4)') == "ab  "
    # A string already wide enough is untouched, never truncated.
    assert run('"hello".pad_start(3)') == "hello"
    assert run('"hello".pad_end(0)') == "hello"
    # Width counts characters, not bytes.
    assert run('"🎉".pad_start(3, ".")') == "..🎉"
    assert run('str(7).pad_start(2, "0")') == "07"


def test_padding_refuses_broken_fills(run):
    with pytest.raises(MontyError, match="single fill character"):
        run('"x".pad_start(3, "ab")')
    with pytest.raises(MontyError, match="single fill character"):
        run('"x".pad_end(3, "")')
    with pytest.raises(MontyError, match="whole width"):
        run('"x".pad_start(2.5)')
    with pytest.raises(MontyError, match="whole width"):
        run('"x".pad_end(-2)')


def test_one_sided_trims(run):
    assert run('"  a  ".trim_start()') == "a  "
    assert run('"  a  ".trim_end()') == "  a"
    assert run('"\\t\\n a".trim_start()') == "a"
    assert run('"a \\t\\n".trim_end()') == "a"
    assert run('"   ".trim_start()') == ""
    assert run('"".trim_end()') == ""
    assert run('"  a  ".trim_start().trim_end()') == run('"  a  ".trim()')


def test_string_methods_check_their_arguments():
    assert errors('"x".starts_with()')[0] == "starts_with wants one prefix string"
    assert errors('"x".ends_with(1)')[0].startswith("ends_with wants str")
    assert errors('"x".index_of()')[0] == "index_of wants one string to look for"
    assert errors('"x".index_of(2)')[0].startswith("index_of wants str")
    assert errors('"x".repeat("3")')[0].startswith("repeat wants num")
    assert errors('"x".pad_start()')[0] == "pad_start wants (width) or (width, fill)"
    assert errors('"x".pad_start("wide")')[0].startswith("pad_start's width wants num")
    assert errors('"x".pad_end(3, 0)')[0].startswith("pad_end's fill wants str")
    assert errors('"x".trim_start(1)')[0] == "trim_start takes no arguments"
    assert errors('"x".trim_end(1)')[0] == "trim_end takes no arguments"
    assert errors('let hit: num? = "ab".index_of("b")') == []
    assert errors('let flag: bool = "ab".starts_with("a")') == []


def test_string_methods_are_not_on_other_types():
    assert "has no method" in errors("[1].repeat(2)")[0]
    assert "has no method" in errors("let n = 3\nn.pad_start(2)")[0]


# round with places


def test_round_keeps_the_asked_decimals(run):
    assert run("round(3.14159, 2)") == 3.14
    assert run("round(3.14159, 4)") == 3.1416
    assert run("round(3.14159, 0)") == 3.0
    assert run("round(3.14159)") == 3.0
    assert run("round(1234.5678, -2)") == 1200.0
    assert run("round(-2.675, 1)") == -2.7


def test_round_lifts_over_distributions(run):
    assert run("sample(round(gauss(10, 0.001), 1))") == 10.0
    assert run("p(round(uniform(0.9, 1.1), 0) near 1) == 1") is True


def test_round_refuses_broken_places(run):
    with pytest.raises(MontyError, match="whole number of places"):
        run("round(3.14, 0.5)")
    assert errors("round(3.14, 1, 2)")[0] == "round wants (value) or (value, places)"
    assert errors('round(3.14, "2")')[0].startswith("round's places wants num")
    assert errors('round("x")')[0].startswith("round wants num")
