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


from lsprotocol import types as lsp

from monty.lsp import Program, _analyze_program, _definition_location, _occ_at


def test_notebook_cells_check_as_one_program():
    program = Program.from_cells([("cell:1", "let street = 1"), ("cell:2", "print(street)\nprint(nope)")])
    per_cell, result = _analyze_program(program)

    assert per_cell["cell:1"] == []
    assert [d.range.start.line for d in per_cell["cell:2"]] == [1]
    assert "unknown name" in per_cell["cell:2"][0].message
    assert result is not None


def test_parse_error_lands_in_the_cell_that_has_it():
    program = Program.from_cells([("cell:1", "let a = 1\n"), ("cell:2", "let b = ")])
    per_cell, result = _analyze_program(program)

    assert per_cell["cell:1"] == []
    assert per_cell["cell:2"][0].range.start.line == 0
    assert result is None


def test_definition_maps_back_to_the_defining_cell():
    program = Program.from_cells([("cell:1", "let street = 1"), ("cell:2", "print(street)")])
    _, result = _analyze_program(program)

    occ = _occ_at(result, lsp.Position(line=0, character=7), program.offset("cell:2"))
    location = _definition_location("cell:2", program, occ)

    assert occ.name == "street"
    assert location.uri == "cell:1"
    assert location.range.start.line == 0
