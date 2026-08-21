import pytest

pytest.importorskip("pygls")


from monty.lsp import _analyze, _word_at


def test_valid_program_has_no_diagnostics():
    diags, result = _analyze("let x = 1\nprint(x)")
    assert diags == []
    assert result is not None


def test_parse_error_becomes_diagnostic():
    diags, result = _analyze("let x = ")
    assert len(diags) == 1
    assert "end of file" in diags[0].message
    assert result is None


def test_type_error_has_column_range():
    diags, _ = _analyze("let x = 1\nlet y: str = x")
    assert len(diags) == 1
    assert diags[0].range.start.line == 1
    assert "wants str" in diags[0].message


def test_unknown_name_diagnostic():
    diags, _ = _analyze("print(nope)")
    assert any("unknown name" in d.message for d in diags)


def test_occurrences_power_hover_and_definition():
    src = "let street = 1\nprint(street)"
    _, result = _analyze(src)
    uses = [o for o in result.occs if o.name == "street"]
    assert len(uses) == 2
    use = next(o for o in uses if o.line == 2)
    assert use.def_line == 1
    assert use.def_col == 5


def test_word_at():
    assert _word_at("print(gauss(1, 2))", 8) == "gauss"
    assert _word_at("a ~ b", 2) == "~"
