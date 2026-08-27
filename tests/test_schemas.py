"""Schema types, Json marshalling, as/as?, two-name as, ??, spread, T[]."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.interp import Interpreter
from monty.parser import parse
from monty.values import MISSING, Duration

RECEIPT = """
type Currency = "USD" or "AUD" or "EUR"
type Item = {label: str, qty: num where it >= 1}
type Receipt = {
  vendor: str,
  currency: Currency = "AUD",
  total: num where it >= 0,
  tax: num?,
  items: Item[],
}
"""

GOOD = '{"vendor": "ACME", "total": 42.5, "items": [{"label": "widget", "qty": 2}]}'


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


# marshalling


def test_as_converts_json(run):
    good = GOOD.replace('"', '\\"')
    r = run(RECEIPT + f'json_text("{good}") as Receipt')
    assert r["vendor"] == "ACME"
    assert r["currency"] == "AUD"  # the default fills
    assert r["tax"] is MISSING
    assert r["items"][0]["qty"] == 2.0


def test_as_reports_every_issue(run):
    bad = '{"total": -4, "currency": "GBP", "items": []}'.replace('"', '\\"')
    with pytest.raises(MontyError) as e:
        run(RECEIPT + f'json_text("{bad}") as Receipt')
    message = str(e.value)
    assert "does not fit Receipt" in message
    assert 'currency: "GBP" is not "USD" or "AUD" or "EUR"' in message
    assert "vendor: missing" in message
    assert "total: -4 fails total >= 0" in message


def test_as_optional_returns_missing(run):
    assert run('type R = {vendor: str}\njson_text("{}") as? R') is MISSING


def test_two_name_as_returns_issues(run):
    src = RECEIPT + 'let value, issues = json_text("{}") as Receipt\nissues'
    issues = run(src)
    assert {issue["path"] for issue in issues} == {"vendor", "total", "items"}


def test_two_name_as_carries_the_value(run):
    src = 'type R = {n: num}\nlet value, issues = json_text("{\\"n\\": 3}") as R\nvalue'
    assert run(src) == {"n": 3.0}


def test_constraint_reads_siblings(run):
    src = (
        "type Span = {start: num, end: num where it > start}\n"
        'json_text("{\\"start\\": 5, \\"end\\": 3}") as? Span'
    )
    assert run(src) is MISSING


def test_string_in_number_field_fails(run):
    src = 'type R = {n: num}\nlet value, issues = json_text("{\\"n\\": \\"3\\"}") as R\nissues'
    assert run(src)[0]["message"] == 'wanted num, got "3"'


def test_as_num_parses_a_string(run):
    assert run('"42.5" as num') == 42.5
    with pytest.raises(MontyError):
        run('"nope" as num')


def test_typed_values_convert(run):
    src = (
        "type Tight = {n: num where it <= 10}\n"
        "let r = {n: 3}\n"
        "r as Tight"
    )
    assert run(src) == {"n": 3.0}


def test_record_composition(run):
    src = (
        "type R = {n: num}\n"
        "type S = R & {d: dur}\n"
        'json_text("{\\"n\\": 1, \\"d\\": 3}") as S'
    )
    assert run(src) == {"n": 1.0, "d": Duration(3.0)}


def test_read_and_json(run, tmp_path):
    p = tmp_path / "data.json"
    p.write_text('{"n": 3}')
    assert run(f'read("{p}")') == '{"n": 3}'
    assert run(f'type R = {{n: num}}\njson("{p}") as R') == {"n": 3.0}
    with pytest.raises(MontyError, match="no such file"):
        run('read("nope.txt")')
    with pytest.raises(MontyError, match="not valid JSON"):
        run('json_text("{nope")')


# ?? and spread


def test_coalesce(run):
    src = (
        "type R = {tax: num?}\n"
        'let r = json_text("{}") as R\n'
        "r.tax ?? 0"
    )
    assert run(src) == 0.0


def test_coalesce_is_lazy(run):
    src = (
        "type R = {tax: num?}\n"
        "let r = {tax: 3} as R\n"
        "let hits = [0]\n"
        "r.tax ?? hits[9]"  # the out-of-range default must never run
    )
    assert run(src) == 3.0


def test_spread(run):
    out = run("let r = {a: 1, b: 2}\n{...r, b: 3, c: 4}")
    assert out == {"a": 1.0, "b": 3.0, "c": 4.0}


# static checks


def test_unknown_type_is_a_check_error():
    assert "unknown type 'Receipt'" in errors("let r: Receipt = 1")[0]


def test_literal_against_union():
    src = 'type C = "USD" or "AUD"\nlet c: C = "GBP"'
    assert '"GBP" is not' in errors(src)[0]


def test_plain_str_needs_as():
    src = 'type C = "USD" or "AUD"\nfn f(s: str) -> C { return s }'
    assert "return type mismatch" in errors(src)[0]


def test_literal_against_refinement():
    src = "fn pay(total: num where it >= 0) { }\npay(-4)"
    assert "fails it >= 0" in errors(src)[0]


def test_branching_on_dist_still_refused_for_unions():
    src = 'type C = "USD" or "AUD"\nlet c: C = "USD"\nif c == "USD" { }'
    assert errors(src) == []


def test_json_has_no_fields():
    assert "Json has no fields" in errors('let raw = json("x.json")\nraw.total')[0]


def test_json_has_no_methods():
    assert "Json has no methods" in errors('json("x.json").map(1)')[0]


def test_coalesce_needs_an_optional():
    assert "can never be missing" in errors("let x = 1\nx ?? 2")[0]


def test_coalesce_types():
    src = "type R = {tax: num?}\nfn f(r: R) -> num { return r.tax ?? 0 }"
    assert errors(src) == []
    src = 'type R = {tax: num?}\nfn f(r: R) -> num { return r.tax ?? "x" }'
    assert "?? wants a default" in errors(src)[0]


def test_spread_wants_a_record():
    assert "can only spread a record" in errors("let x = {...3}")[0]


def test_where_must_be_pure():
    src = 'type R = {p: str where image(it).text() == "x"}'
    assert any("pure" in m for m in errors(src))


def test_where_must_be_bool():
    assert "must be a bool" in errors("type R = {n: num where it + 1}")[0]


def test_default_must_fit():
    src = 'type C = "USD" or "AUD"\ntype R = {c: C = "GBP"}'
    assert "does not fit" in errors(src)[0]


def test_optional_with_default_is_a_parse_error():
    with pytest.raises(MontyError, match="optional and defaulted"):
        parse("type R = {n: num? = 3}")


def test_two_name_let_wants_a_conversion():
    with pytest.raises(MontyError, match="two-name let takes an 'as'"):
        parse("let a, b = 1")


def test_union_members_must_be_literals():
    with pytest.raises(MontyError, match="literal types"):
        parse("type T = num or str")


def test_refined_widens_in_expressions():
    src = "fn f(n: num where it >= 0) -> num { return n + 1 }"
    assert errors(src) == []


# ask with a declared type


def test_ask_with_type(run, tmp_path):
    desk = tmp_path / "desk.jpg"
    desk.write_bytes(b"fake")
    src = RECEIPT + f'image("{desk}").ask(Receipt)'
    out = run(src)
    assert out["vendor"] == "fake vendor"
    assert out["currency"] == "USD"  # first enum member from the fake
    assert out["total"] == 42.0
    assert out["items"][0]["qty"] == 42.0


def test_ask_type_checks_statically(tmp_path):
    src = RECEIPT + 'audio("call.m4a").ask(Receipt)'
    assert "images only" in errors(src)[0]


# T[] syntax and formatting


def test_list_syntax_forms():
    assert errors("fn f(xs: num[]) -> num { return xs[0] }") == []
    assert errors("fn f(xs: list[num]) -> num { return xs[0] }") == []
    assert errors("fn f(xs: num?[]) -> num { return xs[0] ?? 0 }") == []


def test_format_canonicalises():
    out = format_source("fn f(xs: list[num]) -> num {\n  return xs[0]\n}\n")
    assert "xs: num[]" in out


def test_format_new_syntax_round_trips():
    src = (
        'type Currency = "USD" or "AUD"\n'
        "\n"
        "type Receipt = {\n"
        "  currency: Currency = \"AUD\",\n"
        "  tax: num?,\n"
        "  total: num where it >= 0,\n"
        "  vendor: str,\n"
        "}\n"
        "\n"
        'let r = json("x.json") as Receipt\n'
        "let t = r.tax ?? 0\n"
        "let s = {...r, seen: 3s}\n"
        'let q = json("x.json") as? Receipt\n'
        'let v, issues = json("x.json") as Receipt\n'
    )
    assert format_source(src) == src


def test_type_keywords_are_reserved():
    with pytest.raises(MontyError):
        parse("let type = 1")
    with pytest.raises(MontyError):
        parse("let as = 1")
    with pytest.raises(MontyError):
        parse("let where = 1")


def test_types_persist_in_a_session():
    interp = Interpreter()
    interp.run("type R = {n: num}")
    assert interp.run('json_text("{\\"n\\": 1}") as R') == {"n": 1.0}


# two-name as and @ T[]


ROWS = 'json_text("[{\\"id\\": \\"A\\", \\"n\\": 5}, {\\"id\\": \\"B\\", \\"n\\": -1}]")'


def test_two_name_as_partitions_a_list(run):
    src = (
        "type R = {id: str, n: num where it >= 0}\n"
        f"let good, bad = {ROWS} as R[]\n"
        "len(good) * 10 + len(bad)"
    )
    assert run(src) == 11.0


def test_partition_issue_paths_carry_the_row(run):
    src = (
        "type R = {id: str, n: num where it >= 0}\n"
        f"let good, bad = {ROWS} as R[]\n"
        "bad[0].path + \" \" + bad[0].message"
    )
    assert run(src) == "[1].n -1 fails n >= 0"


def test_partition_underscore(run):
    src = (
        "type R = {id: str, n: num where it >= 0}\n"
        f"let good, _ = {ROWS} as R[]\n"
        "good[0].id"
    )
    assert run(src) == "A"


def test_partition_wants_a_list(run):
    with pytest.raises(MontyError, match="wants a list"):
        run('type R = {n: num}\nlet g, b = json_text("{}") as R[]')


def test_single_name_as_stays_strict(run):
    with pytest.raises(MontyError, match="does not fit R\\[\\]"):
        run('type R = {n: num}\nlet x = json_text("[{}]") as R[]')


def test_two_name_let_refuses_optional_as():
    with pytest.raises(MontyError, match="two-name let takes an 'as'"):
        parse("let a, b = raw as? R")


def test_at_type_sifts(run):
    src = (
        "type R = {id: str, n: num where it >= 0}\n"
        f"let good = {ROWS} @ R[]\n"
        "good[0].id"
    )
    assert run(src) == "A"


def test_at_type_static_type():
    src = (
        "type R = {n: num}\n"
        'fn f(rows: Json) -> R[] { return rows @ R[] }'
    )
    assert errors(src) == []


def test_at_type_wants_rows():
    src = "type R = {n: num}\nlet x = 1 @ R[]"
    assert "sifts Json or a list" in errors(src)[0]


def test_at_number_still_filters(run):
    # the numeric form of @ is untouched
    assert run("(gauss(10, 1) > 0) @ 0.5") is True


def test_partition_formats():
    src = (
        "type R = {\n  n: num,\n}\n"
        '\nlet good, bad = json("x.json") as R[]\n'
        'let quick = json("x.json") @ R[]\n'
    )
    assert format_source(src) == src


# membership unions: str in [...]


def test_membership_type_is_a_union(run):
    src = (
        'type Currency = str in ["USD", "AUD", "EUR", "GBP", "JPY"]\n'
        'type R = {c: Currency}\n'
        'json_text("{\\"c\\": \\"GBP\\"}") as R'
    )
    assert run(src) == {"c": "GBP"}


def test_membership_and_or_forms_are_the_same_type():
    src = (
        'type A = str in ["x", "y"]\n'
        'type B = "x" or "y"\n'
        "fn f(a: A) -> B { return a }\n"
        "fn g(b: B) -> A { return b }"
    )
    assert errors(src) == []


def test_membership_rejection_message(run):
    src = (
        'type Currency = str in ["USD", "AUD", "EUR", "GBP", "JPY"]\n'
        "type R = {c: Currency}\n"
        'let value, issues = json_text("{\\"c\\": \\"XXX\\"}") as R\nissues'
    )
    out = run(src)
    assert out[0]["message"] == '"XXX" is not str in ["USD", "AUD", "EUR", "GBP", "JPY"]'


def test_membership_literal_check_at_compile_time():
    src = 'type D = num in [1, 2, 3, 4, 5, 6]\nlet d: D = 7'
    assert "is not num in [1, 2, 3, 4, 5, 6]" in errors(src)[0]


def test_membership_base_must_match():
    with pytest.raises(MontyError, match="base type is str"):
        parse('type C = str in [1, 2]')


def test_membership_base_must_be_primitive():
    with pytest.raises(MontyError, match="starts from num, str or bool"):
        parse('type C = Image in ["a"]')


def test_membership_wants_literals():
    with pytest.raises(MontyError, match="literal values"):
        parse("type C = num in [x]")


def test_short_unions_stay_or_form():
    from monty.lexer import lex
    from monty.parser import Parser
    from monty.types import pretty_type

    t = Parser(lex('str in ["a", "b"]')).type_expr()
    assert pretty_type(t) == '"a" or "b"'
    t = Parser(lex('str in ["a", "b", "c", "d"]')).type_expr()
    assert pretty_type(t) == 'str in ["a", "b", "c", "d"]'


def test_assigning_into_json_is_a_clean_error():
    # a Json target must report, not crash the checker
    msgs = errors('let raw = json_text("{}")\nraw.total = 1')
    assert "Json has no fields" in msgs[0]


def test_assigning_an_unknown_field_still_reports():
    assert "record has no field 'b'" in errors("let r = {a: 1}\nr.b = 2")[0]


# an annotated let converts Json on its own


def test_an_annotated_let_converts_json_without_an_as(run):
    good = GOOD.replace('"', '\\"')
    r = run(RECEIPT + f'let r: Receipt = json_text("{good}")\nr')
    assert (r["vendor"], r["currency"], r["items"][0]["qty"]) == ("ACME", "AUD", 2.0)


def test_an_annotated_let_from_json_does_not_type_error():
    good = GOOD.replace('"', '\\"')
    assert errors(RECEIPT + f'let r: Receipt = json_text("{good}")') == []


def test_a_let_conversion_fails_the_way_an_as_does(run):
    bad = '{"vendor": "ACME", "items": []}'.replace('"', '\\"')
    with pytest.raises(MontyError) as caught:
        run(RECEIPT + f'let r: Receipt = json_text("{bad}")')
    assert "total" in caught.value.render()


def test_an_argument_still_wants_the_cast_written():
    # A conversion inside a call would fail out of sight of the call site.
    msgs = errors(
        RECEIPT + 'fn f(r: Receipt) -> str { return r.vendor }\nf(json_text("{}"))'
    )
    assert msgs and "wants Receipt" in msgs[0]


def test_a_return_still_wants_the_cast_written():
    msgs = errors(
        RECEIPT + 'fn f() -> Receipt { return json_text("{}") }'
    )
    assert msgs and "Receipt" in msgs[0]


def test_a_json_annotation_leaves_the_value_as_json(run):
    from monty.values import JsonValue

    assert isinstance(run('let j: Json = json_text("{\\"a\\": 1}")\nj'), JsonValue)


def test_a_non_json_source_is_still_checked():
    assert "let x" in errors("let x: num = \"a\"")[0]
