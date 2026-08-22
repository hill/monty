import pytest

from monty.cells import analyze_cell, notebook_errors, parse_notebook

SOURCE = """# %% [markdown] introduction
# # Analysis
#
# This stays readable in Git.

# %% inputs
let cutoff = slider(0, 1, value: 0.8)
cutoff

# %% results
let result = gauss(10, 2) > cutoff
hist(result)
"""


def test_parses_code_and_markdown_cells():
    document = parse_notebook(SOURCE)

    assert [cell.kind for cell in document.cells] == ["markdown", "code", "code"]
    assert [cell.name for cell in document.cells] == ["introduction", "inputs", "results"]
    assert document.cells[0].display_source == "# Analysis\n\nThis stays readable in Git."


def test_replaces_only_one_cell_and_checks_revision():
    document = parse_notebook(SOURCE)

    updated = document.replace_cell(1, "let cutoff = slider(0, 1, value: 0.9)\ncutoff")

    assert "value: 0.9" in updated
    assert document.cells[0].source in updated
    assert document.cells[2].source in updated
    assert parse_notebook(updated).revision != document.revision


def test_replace_cell_preserves_crlf_line_endings():
    source = "# %% value\r\nlet x = 1\r\nx\r\n"
    document = parse_notebook(source)

    updated = document.replace_cell(0, "let x = 2\nx")

    assert updated == "# %% value\r\nlet x = 2\r\nx\r\n"


def test_replace_cells_applies_multiple_minimal_edits():
    document = parse_notebook(SOURCE)

    updated = document.replace_cells(
        {
            1: "let cutoff = slider(0, 1, value: 0.6)\ncutoff",
            2: "let result = gauss(20, 2) > cutoff\nboxplot(result)",
        }
    )

    assert "value: 0.6" in updated
    assert "gauss(20, 2)" in updated
    assert document.cells[0].source in updated


def test_analyzes_dependencies_and_effects():
    document = parse_notebook(SOURCE)
    inputs = analyze_cell(document.cells[1])
    results = analyze_cell(document.cells[2])

    assert inputs.definitions == {"cutoff"}
    assert results.definitions == {"result"}
    assert results.references == {"cutoff"}
    assert document.dependencies()[2] == {1}
    assert not results.effectful


def test_media_operations_are_effectful():
    cell = parse_notebook(
        '# %% media\nlet hits = image("street.jpg").find("car")\nhits\n'
    ).cells[0]

    assert analyze_cell(cell).effectful


def test_duplicate_human_cell_names_and_definitions_are_errors():
    document = parse_notebook("# %% same\nlet x = 1\n# %% same\nlet x = 2\n")

    assert notebook_errors(document) == [
        "duplicate cell name 'same'",
        "name 'x' is defined by both cell 0 and cell 1",
    ]


def test_cross_cell_mutation_is_a_notebook_error():
    document = parse_notebook("# %% first\nlet x = 1\n# %% second\nx = 2\n")

    assert notebook_errors(document) == [
        "cell 1 mutates 'x' from cell 0; define a new value with let instead"
    ]


def test_cell_markers_inside_multiline_strings_are_ignored():
    document = parse_notebook('# %% first\nlet text = "one\n# %% not-a-cell\ntwo"\n')

    assert len(document.cells) == 1
    assert document.cells[0].name == "first"


def test_quotes_in_comments_do_not_hide_later_cell_markers():
    document = parse_notebook('# %% [markdown] prose\n# A "quote\n# %% code\n1\n')

    assert [cell.name for cell in document.cells] == ["prose", "code"]


def test_bad_cell_source_uses_normal_parser_errors():
    cell = parse_notebook("# %% bad\nlet x =\n").cells[0]

    with pytest.raises(Exception, match="unexpected end"):
        analyze_cell(cell)
