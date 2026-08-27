"""The marshalling engine on its own.

`as`, `as?`, `validate()` and schema-directed ask all run through
`convert`, so every arm here is reachable from the language. Calling it
directly pins the arms a program would have to be contrived to reach,
and pins the issue paths, which are what a user actually reads.
"""

import pytest

from monty import types as T
from monty import validate as V
from monty.errors import MontyError
from monty.parser import parse
from monty.values import MISSING, Duration, JsonValue


def pred(src: str):
    """A where predicate as the checker would hand it over."""
    return parse(src)[0].expr


def refined(base: T.Type, src: str) -> T.RefinedT:
    return T.RefinedT(base, pred(src))


def issues(value, t: T.Type) -> list[tuple[str, str]]:
    return V.convert(value, t)[1]


def ok(value, t: T.Type):
    got, found = V.convert(value, t)
    assert found == [], found
    return got


# ---- the primitives --------------------------------------------------


@pytest.mark.parametrize(
    ("value", "want"), [(1, 1.0), (1.5, 1.5), (0, 0.0), (-2, -2.0)]
)
def test_num_widens_to_float(value, want):
    got = ok(value, T.NUM)
    assert got == want and isinstance(got, float)


@pytest.mark.parametrize("value", [True, False, "1", None, [], {}])
def test_num_refuses_everything_else(value):
    # true is an int in Python and would otherwise arrive as 1.0.
    assert issues(value, T.NUM)[0][1].startswith("wanted num" if value is not None else "missing")


def test_str_takes_only_a_string():
    assert ok("a", T.STR) == "a"
    assert issues(1, T.STR) == [("", "wanted str, got 1")]


def test_bool_takes_only_a_bool():
    assert ok(True, T.BOOL) is True
    assert issues(1, T.BOOL) == [("", "wanted bool, got 1")]


def test_dur_takes_a_duration_or_a_number():
    assert ok(Duration(3.0), T.DUR) == Duration(3.0)
    assert ok(3, T.DUR) == Duration(3.0)
    assert issues(True, T.DUR)[0][1] == "wanted dur, got true"
    assert issues("3s", T.DUR)[0][1] == 'wanted dur, got "3s"'


def test_json_takes_anything_and_wraps_it():
    got = ok({"a": [1]}, T.JSONT)
    assert isinstance(got, JsonValue) and got.data == {"a": [1]}


def test_a_json_value_is_unwrapped_before_conversion():
    assert ok(JsonValue(1), T.NUM) == 1.0


def test_a_type_with_no_conversion_says_so():
    assert issues(1, T.StreamT(T.NUM))[0][1] == "cannot convert into Stream[num]"


# ---- optionals and absence -------------------------------------------


@pytest.mark.parametrize("absent", [None, MISSING])
def test_an_optional_absorbs_absence(absent):
    assert ok(absent, T.OptT(T.NUM)) is MISSING


def test_an_optional_still_checks_a_present_value():
    assert ok(1, T.OptT(T.NUM)) == 1.0
    assert issues("a", T.OptT(T.NUM))[0][1] == 'wanted num, got "a"'


def test_absence_against_a_required_type_is_an_issue():
    assert issues(None, T.NUM) == [("", "missing")]


# ---- literals and unions ---------------------------------------------


def test_a_literal_matches_only_itself():
    assert ok("USD", T.lit("USD")) == "USD"
    assert issues("AUD", T.lit("USD")) == [("", '"AUD" is not "USD"')]


def test_a_literal_of_the_wrong_kind_reports_the_literal():
    assert issues(1, T.lit("USD"))[0][1] == '1 is not "USD"'


def test_true_is_not_the_number_one():
    # bool is an int in Python, so `1` must not satisfy the literal true.
    assert issues(1, T.lit(True))[0][1] == "1 is not true"
    assert ok(True, T.lit(True)) is True


CURRENCY = T.UnionT((T.lit("USD"), T.lit("AUD"), T.lit("EUR")))


@pytest.mark.parametrize("member", ["USD", "AUD", "EUR"])
def test_a_union_takes_any_member(member):
    assert ok(member, CURRENCY) == member


def test_a_union_names_itself_when_nothing_matches():
    assert issues("GBP", CURRENCY)[0][1] == '"GBP" is not "USD" or "AUD" or "EUR"'
    assert issues(1, CURRENCY)[0][1].startswith("1 is not")


# ---- refinements -----------------------------------------------------


NON_NEGATIVE = refined(T.NUM, "it >= 0")


def test_a_refinement_passes_its_predicate():
    assert ok(5, NON_NEGATIVE) == 5.0


def test_a_refinement_reports_the_value_and_the_rule():
    assert issues(-1, NON_NEGATIVE) == [("", "-1 fails it >= 0")]


def test_a_refinement_whose_base_fails_never_runs_the_predicate():
    assert issues("a", NON_NEGATIVE) == [("", 'wanted num, got "a"')]


def test_a_predicate_that_cannot_run_is_reported_not_raised():
    message = issues(1, refined(T.NUM, "nope"))[0][1]
    assert message.startswith("constraint nope could not be evaluated")
    assert "nope" in message


def test_a_field_predicate_reads_in_the_field_s_own_name():
    t = T.record({"total": NON_NEGATIVE})
    assert issues({"total": -1}, t) == [("total", "-1 fails total >= 0")]


def test_a_predicate_sees_its_siblings():
    t = T.record({"low": T.NUM, "high": refined(T.NUM, "it >= low")})
    assert ok({"low": 1, "high": 2}, t) == {"low": 1.0, "high": 2.0}
    assert issues({"low": 3, "high": 2}, t)[0][0] == "high"


# ---- lists -----------------------------------------------------------


def test_a_list_converts_element_by_element():
    assert ok([1, 2], T.ListT(T.NUM)) == [1.0, 2.0]


def test_a_list_reports_every_bad_element_with_its_index():
    assert issues([1, "a", "b"], T.ListT(T.NUM)) == [
        ("[1]", 'wanted num, got "a"'),
        ("[2]", 'wanted num, got "b"'),
    ]


def test_a_non_list_says_so():
    assert issues(1, T.ListT(T.NUM)) == [("", "wanted a list, got 1")]


def test_an_empty_list_fits_any_element_type():
    assert ok([], T.ListT(T.NUM)) == []


# ---- records ---------------------------------------------------------


ITEM = T.record({"label": T.STR, "qty": T.NUM})
RECEIPT = T.record(
    {"vendor": T.STR, "currency": CURRENCY, "tax": T.OptT(T.NUM), "items": T.ListT(ITEM)},
    {"currency": "AUD"},
)


def test_a_record_fills_defaults_and_empties_optionals():
    got = ok({"vendor": "ACME", "items": []}, RECEIPT)
    assert got == {"vendor": "ACME", "currency": "AUD", "tax": MISSING, "items": []}


def test_a_missing_required_field_is_named():
    assert ("vendor", "missing") in issues({"items": []}, RECEIPT)


@pytest.mark.parametrize("absent", [None, MISSING])
def test_an_explicit_absence_is_the_same_as_a_missing_key(absent):
    assert ok({"vendor": "ACME", "items": [], "currency": absent}, RECEIPT)["currency"] == "AUD"


def test_a_nested_issue_carries_the_whole_path():
    bad = {"vendor": "ACME", "items": [{"label": "w", "qty": "two"}]}
    assert issues(bad, RECEIPT) == [("items[0].qty", 'wanted num, got "two"')]


def test_a_non_record_says_so():
    assert issues(1, RECEIPT) == [("", "wanted a record, got 1")]
    assert issues([], RECEIPT)[0][1].startswith("wanted a record")


def test_a_broken_sibling_hides_a_constraint_that_could_not_run():
    """One cause, one finding. A predicate over a field that failed
    structurally cannot run, and saying so twice reads as two problems."""
    t = T.record({"low": T.NUM, "high": refined(T.NUM, "it >= low")})
    found = issues({"low": "a", "high": 2}, t)
    assert found == [("low", 'wanted num, got "a"')]


def test_a_field_with_its_own_issue_skips_its_predicate():
    t = T.record({"total": NON_NEGATIVE})
    assert issues({"total": "a"}, t) == [("total", 'wanted num, got "a"')]


# ---- sift ------------------------------------------------------------


def test_sift_keeps_the_rows_that_fit_and_reports_the_rest():
    good, found = V.sift([1, "a", 2], T.NUM)
    assert good == [1.0, 2.0]
    assert found == [("[1]", 'wanted num, got "a"')]


def test_sift_unwraps_a_json_value():
    assert V.sift(JsonValue([1, 2]), T.NUM)[0] == [1.0, 2.0]


def test_sift_on_something_that_is_not_a_list_raises():
    with pytest.raises(MontyError) as caught:
        V.sift(1, T.NUM)
    assert "as each wants a list of rows, got 1" in caught.value.message


# ---- the error a failed conversion renders ---------------------------


def test_a_conversion_error_lists_every_issue_under_its_path():
    found = issues({"items": []}, RECEIPT)
    error = V.conversion_error({}, RECEIPT, found, "payload", "Receipt", 3)
    assert error.render().splitlines()[0].endswith("payload does not fit Receipt")
    assert "  vendor: missing" in error.render()
    assert error.line == 3


def test_a_long_source_expression_is_elided():
    error = V.conversion_error({}, T.NUM, [("", "missing")], "x" * 60, "num", 1)
    assert "x" * 37 + "... does not fit num" in error.message


def test_the_root_path_is_shown_as_a_dollar():
    error = V.conversion_error(1, T.NUM, [("", "missing")], "x", "num", 1)
    assert "  $: missing" in error.message


# ---- the JSON Schema projection --------------------------------------


def test_a_record_projects_to_an_object_schema():
    schema = V.json_schema(RECEIPT)
    assert schema["type"] == "object"
    assert sorted(schema["required"]) == ["items", "vendor"]
    assert schema["properties"]["currency"]["default"] == "AUD"


def test_a_union_projects_to_an_enum():
    assert V.json_schema(T.record({"c": CURRENCY}))["properties"]["c"] == {
        "enum": ["USD", "AUD", "EUR"]
    }


def test_a_literal_projects_to_a_const():
    assert V.json_schema(T.record({"k": T.lit(1)}))["properties"]["k"] == {"const": 1.0}


@pytest.mark.parametrize(
    ("src", "key"),
    [("it >= 0", "minimum"), ("it > 0", "exclusiveMinimum"),
     ("it <= 9", "maximum"), ("it < 9", "exclusiveMaximum")],
)
def test_a_numeric_bound_travels(src, key):
    schema = V.json_schema(T.record({"n": refined(T.NUM, src)}))["properties"]["n"]
    assert schema["type"] == "number" and key in schema


@pytest.mark.parametrize("src", ["it != 0", "not it", "len(it) > 2", "0 <= it"])
def test_a_constraint_the_projection_cannot_express_is_dropped(src):
    """It still runs at the boundary, so a schema that cannot say it is
    less precise, never wrong."""
    schema = V.json_schema(T.record({"n": refined(T.NUM, src)}))["properties"]["n"]
    assert schema == {"type": "number"}


def test_a_duration_projects_as_a_number():
    assert V.json_schema(T.record({"d": T.DUR}))["properties"]["d"] == {"type": "number"}


def test_a_list_projects_to_an_array_of_its_element():
    assert V.json_schema(T.record({"xs": T.ListT(T.STR)}))["properties"]["xs"] == {
        "type": "array",
        "items": {"type": "string"},
    }


def test_a_nested_record_projects_whole():
    inner = V.json_schema(T.record({"r": ITEM}))["properties"]["r"]
    assert inner["required"] == ["label", "qty"]


def test_an_optional_field_is_not_required_and_projects_its_inner_type():
    schema = V.json_schema(T.record({"tax": T.OptT(T.NUM)}))
    assert schema["required"] == []
    assert schema["properties"]["tax"] == {"type": "number"}


def test_a_type_the_projection_has_no_word_for_is_left_open():
    assert V.json_schema(T.record({"s": T.StreamT(T.NUM)}))["properties"]["s"] == {}


def test_a_duration_default_travels_as_its_seconds():
    schema = V.json_schema(T.record({"d": T.DUR}, {"d": Duration(3.0)}))
    assert schema["properties"]["d"]["default"] == 3.0
