import pytest

from monty.cells import analyze_cell, notebook_errors, parse_notebook


def analysis(source: str):
    """What one code cell holding this source defines, reads and does."""
    return analyze_cell(parse_notebook(f"# %% c\n{source}\n").cells[0])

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

    updated = document.replace_cells({1: "let cutoff = slider(0, 1, value: 0.9)\ncutoff"})

    assert "value: 0.9" in updated
    assert document.cells[0].source in updated
    assert document.cells[2].source in updated
    assert parse_notebook(updated).revision != document.revision


def test_replace_cell_preserves_crlf_line_endings():
    source = "# %% value\r\nlet x = 1\r\nx\r\n"
    document = parse_notebook(source)

    updated = document.replace_cells({0: "let x = 2\nx"})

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


def test_a_file_without_markers_is_one_cell():
    document = parse_notebook("let x = 1\n")

    assert len(document.cells) == 1
    assert document.cells[0].name is None
    assert document.cells[0].source == "let x = 1\n"


def test_code_before_the_first_marker_becomes_its_own_cell():
    document = parse_notebook('use "packages/web" as web\n# %% body\n1\n')

    assert [cell.name for cell in document.cells] == [None, "body"]
    assert document.cells[0].source == 'use "packages/web" as web\n'


def test_markdown_renders_a_comment_with_no_space_after_the_hash():
    cell = parse_notebook("# %% [markdown] m\n#tight\n").cells[0]

    assert cell.display_source == "tight"


def test_an_escaped_quote_does_not_end_a_string():
    document = parse_notebook('# %% first\nlet text = "a\\"\n# %% not-a-cell\n"\n')

    assert len(document.cells) == 1


# names and annotations


def test_a_builtin_is_not_a_reference():
    assert analysis("print(len([1]))").references == set()


def test_an_annotation_names_a_type_the_cell_does_not_define():
    assert analysis("let x: Widget = 1").references == {"Widget"}
    assert analysis("type Widget = num\nlet x: Widget = 1").references == set()


def test_a_type_parameter_is_not_a_reference():
    result = analysis("type Pair[T] = {a: T, b: Other}")

    assert result.definitions == {"Pair"}
    assert result.references == {"Other"}


def test_a_conversion_names_its_type():
    assert analysis("let r = v as Widget").references == {"v", "Widget"}


def test_a_record_field_name_is_not_a_reference():
    assert analysis("let r = {a: b}").references == {"b"}


# expressions


def test_a_function_literal_reads_the_scope_around_it():
    result = analysis(
        "let f = fn(a: num, b: num = other) -> Widget {\n  return a + outer\n}"
    )

    assert result.definitions == {"f"}
    assert result.references == {"other", "outer", "Widget"}


def test_a_function_literal_destructures_a_parameter():
    result = analysis("let f = fn({a, b}: Row) {\n  return a + b\n}")

    assert result.references == {"Row"}


def test_a_function_literal_carries_the_effects_of_its_body():
    assert analysis("let f = fn() {\n  print(1)\n}").effectful
    assert analysis('let f = fn(a: num = read("x")) {\n  return a\n}').effectful


def test_a_match_reads_its_subject_guards_and_arms():
    result = analysis(
        "let y = match subject {\n"
        "  {a} if a > limit => a\n"
        "  _ => {\n"
        "    let z = fallback\n"
        "    z\n"
        "  }\n"
        "}"
    )

    assert result.definitions == {"y"}
    assert result.references == {"subject", "limit", "fallback"}


def test_a_match_is_effectful_when_any_part_of_it_is():
    assert analysis("let y = match s {\n  _ => print(1)\n}").effectful
    assert analysis('let y = match s {\n  _ if read("f") => 1\n}').effectful
    assert analysis("let y = match s {\n  _ => {\n    print(1)\n  }\n}").effectful


def test_a_media_method_is_effectful_wherever_it_sits():
    assert analysis('let answer = clip.ask("what happens")').effectful
    assert not analysis("let n = xs.map(f)").effectful


# statements


def test_a_destructuring_let_binds_every_name():
    result = analysis("let {a, b} = r")

    assert result.definitions == {"a", "b"}
    assert result.references == {"r"}


def test_a_paired_let_binds_the_value_and_the_issues():
    result = analysis("let value, issues = payload as Row")

    assert result.definitions == {"value", "issues"}
    assert result.references == {"payload", "Row"}


def test_assignment_is_effectful_and_names_what_it_mutates():
    assert analysis("x = 1").mutations == {"x"}
    assert analysis("x = 1").effectful
    assert analysis("let x = 1\nx = 2").mutations == set()


def test_a_function_definition_reads_the_cell_around_it():
    result = analysis("fn h[T](x: T, y: num = start) -> T {\n  return x + gain\n}")

    assert result.definitions == {"h"}
    assert result.references == {"start", "gain"}


def test_a_destructured_parameter_of_a_function_definition():
    assert analysis("fn h({a}: Row) {\n  return a\n}").references == {"Row"}


def test_an_if_walks_both_branches():
    result = analysis("if flag {\n  print(1)\n} else {\n  let b = other\n}")

    assert result.references == {"flag", "other"}
    assert result.effectful


def test_a_loop_binds_its_variable():
    assert analysis("for x in xs {\n  x\n}").references == {"xs"}
    assert analysis("for {a} in rows {\n  a\n}").references == {"rows"}


def test_a_while_loop_reads_its_condition():
    assert analysis("while flag {\n  let x = other\n}").references == {"flag", "other"}


def test_a_bare_return_reads_nothing():
    assert analysis("fn f(c: bool) {\n  if c {\n    return\n  }\n  return v\n}").references == {"v"}


def test_a_generator_reads_what_it_yields():
    assert analysis("fn g() {\n  yield item\n}").references == {"item"}


def test_a_test_block_is_never_effectful():
    result = analysis('test "t" {\n  print(1)\n  assert x == 1\n}')

    assert not result.effectful
    assert result.references == {"x"}


def test_a_parameterized_test_binds_its_case():
    assert analysis('test "t" for c in cases {\n  assert c == 1\n}').references == {"cases"}
    assert analysis('test "t" for {a} in cases {\n  assert a == 1\n}').references == {"cases"}


def test_use_binds_its_alias():
    result = analysis('use "packages/sqlite" as sqlite\nsqlite.open("f")')

    assert result.definitions == {"sqlite"}
    assert result.references == set()


def test_foreign_declarations_bind_their_names():
    result = analysis('foreign "sqlite3" {\n  fn sqlite3_open(path: cstr) -> i32\n}\nsqlite3_open("f")')

    assert result.definitions == {"sqlite3_open"}
    assert result.references == set()


def test_native_declarations_bind_their_names():
    result = analysis(
        "native type Db\nnative fn open[T](path: str) -> Db\nnative fn touch(p: Widget)"
    )

    assert result.definitions == {"Db", "open", "touch"}
    assert result.references == {"Widget"}


def test_a_hook_is_never_effectful():
    result = analysis("before {\n  print(setup)\n}")

    assert not result.effectful
    assert result.references == {"setup"}


def test_an_assert_walks_whichever_half_it_has():
    assert analysis("assert x == 1").references == {"x"}
    assert analysis("assert fails {\n  print(1)\n}").effectful


# structure: rename, insert and delete rebuild the file from its markers


def test_rename_rewrites_only_the_marker_line():
    from monty.cells import parse_notebook

    document = parse_notebook("# %% one\nlet a = 1\n\n# %% [markdown] intro\n# hello\n")
    assert document.rename_cell(0, "first") == "# %% first\nlet a = 1\n\n# %% [markdown] intro\n# hello\n"
    assert document.rename_cell(1, None) == "# %% one\nlet a = 1\n\n# %% [markdown]\n# hello\n"


def test_insert_puts_a_marked_cell_after_the_given_one():
    from monty.cells import parse_notebook

    document = parse_notebook("# %% one\nlet a = 1\n# %% two\na\n")
    assert document.insert_cell(0, "markdown", "# \n\n") == "# %% one\nlet a = 1\n# %% [markdown]\n# \n\n# %% two\na\n"
    assert document.insert_cell(-1, "code", "\n") == "# %%\n\n# %% one\nlet a = 1\n# %% two\na\n"
    assert document.insert_cell(1, "code", "\n") == "# %% one\nlet a = 1\n# %% two\na\n# %%\n\n"


def test_a_cell_cannot_go_above_the_preamble_and_a_preamble_has_no_name():
    import pytest

    from monty.cells import parse_notebook

    document = parse_notebook("let x = 1\n# %% a\nx\n")
    with pytest.raises(ValueError, match="above the text"):
        document.insert_cell(-1, "code", "\n")
    with pytest.raises(ValueError, match="no name"):
        document.rename_cell(0, "top")
    with pytest.raises(ValueError, match="letters, digits"):
        document.rename_cell(1, "not a name")


def test_delete_removes_a_cell_and_its_marker():
    from monty.cells import parse_notebook

    document = parse_notebook("# %% one\nlet a = 1\n# %% two\na\n")
    assert document.delete_cell(0) == "# %% two\na\n"


def test_convert_turns_code_into_a_comment_block_and_back():
    from monty.cells import parse_notebook

    document = parse_notebook("# %% one\nlet a = 1\n\n# %% two\na\n")
    as_text = document.convert_cell(0, "markdown")
    assert as_text == "# %% [markdown] one\n# let a = 1\n\n# %% two\na\n"
    assert parse_notebook(as_text).convert_cell(0, "code") == "# %% one\nlet a = 1\n\n# %% two\na\n"
