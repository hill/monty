"""The inline test system: test blocks, parameterized cases, assert,
assert fails, before/after hooks, and the `monty test` command."""

import pytest

from monty import cli
from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.parser import parse


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


def write(tmp_path, name: str, source: str):
    path = tmp_path / name
    path.write_text(source)
    return path


# parsing and placement


def test_test_block_parses():
    stmts = parse('test "it works" {\n  assert 1 == 1\n}')
    assert stmts[0].name == "it works"
    assert stmts[0].cases is None


def test_parameterized_reuses_the_pattern_parser():
    stmts = parse(
        'test "adds" for {a, b} in [{a: 1, b: 2}] {\n  assert a + b == 3\n}'
    )
    assert stmts[0].pattern is not None
    assert stmts[0].cases is not None


def test_test_must_be_top_level():
    with pytest.raises(MontyError, match="top level"):
        parse('fn f() {\n  test "no" { }\n}')


def test_test_wants_a_quoted_name():
    with pytest.raises(MontyError, match="a plain name"):
        parse("test nope { }")


def test_hooks_are_soft_keywords(run):
    # `before` and `after` stay usable as ordinary names
    assert run("let before = 1\nlet after = 2\nbefore + after") == 3.0


# checking


def test_test_bodies_are_checked():
    assert "unknown name" in errors('test "x" {\n  assert nope == 1\n}')[0]


def test_test_names_must_be_unique():
    src = 'test "same" {\n  assert true\n}\ntest "same" {\n  assert true\n}'
    assert "duplicate test name" in errors(src)[0]


def test_case_variables_are_typed():
    src = 'test "x" for {a} in [{a: 1}] {\n  assert a + "s" == 1\n}'
    assert any("cannot +" in m for m in errors(src))


def test_assert_wants_a_bool():
    assert "condition must be a bool" in errors('test "x" {\n  assert 3\n}')[0]


def test_assert_on_a_distribution_asks_for_confidence():
    src = 'test "x" {\n  assert gauss(1, 1) > 0\n}'
    assert "without a confidence level" in errors(src)[0]


def test_hooks_must_precede_tests():
    src = 'test "x" {\n  assert true\n}\nbefore {\n  let a = 1\n}'
    assert "must come before" in errors(src)[0]


def test_before_names_are_visible_to_tests():
    src = 'before {\n  let base = 3\n}\ntest "x" {\n  assert base == 3\n}'
    assert errors(src) == []


# running


def test_monty_run_skips_tests(run, capsys):
    run('print("ran")\ntest "x" {\n  assert false\n}')
    assert capsys.readouterr().out == "ran\n"


def test_passing_tests(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "passes" {\n  assert 1 + 1 == 2\n}')
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 0
    assert "1 passed" in capsys.readouterr().out


def test_failing_test_reports_both_sides(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "fails" {\n  assert 1 + 1 == 3\n}')
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 1
    captured = capsys.readouterr()
    assert "assert 1 + 1 == 3" in captured.err
    assert "left:  2" in captured.err
    assert "right: 3" in captured.err
    assert "1 FAILED" in captured.out


def test_each_case_is_its_own_test(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        'test "adds" for {a, want} in [\n'
        "  {a: 1, want: 1},\n"
        "  {a: 2, want: 99},\n"
        "] {\n  assert a == want\n}",
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 1
    captured = capsys.readouterr()
    assert "1 passed, 1 failed" in captured.out
    assert 'adds {a: 2, want: 99}' in captured.err  # the case names itself


def test_assert_fails(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        'test "catches" {\n  assert fails {\n    json_text("{nope")\n  }\n}\n'
        'test "wrongly expects failure" {\n  assert fails {\n    let x = 1\n  }\n}',
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 1
    captured = capsys.readouterr()
    assert "1 passed, 1 failed" in captured.out
    assert "expected to fail, and did not" in captured.err


def test_hooks_run_around_each_test(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        "before {\n  let base = [1, 2]\n}\n"
        'test "one" {\n  assert len(base) == 2\n}\n'
        'test "two" {\n  assert base[0] == 1\n}',
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 0
    assert "2 passed" in capsys.readouterr().out


def test_teardown_runs_after_a_failure(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        'before {\n  let n = 1\n}\nafter {\n  print("cleaned")\n}\n'
        'test "fails" {\n  assert n == 2\n}',
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 1
    assert "cleaned" in capsys.readouterr().err


def test_one_failure_does_not_block_later_tests(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        'test "first" {\n  assert false\n}\ntest "second" {\n  assert true\n}',
    )
    monkeypatch.chdir(tmp_path)
    cli._test_project()
    assert "1 passed, 1 failed" in capsys.readouterr().out


def test_filter_selects_by_name(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        'test "alpha" {\n  assert true\n}\ntest "beta" {\n  assert true\n}',
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project("alpha") == 0
    assert "1 passed" in capsys.readouterr().out


def test_files_without_tests_are_never_executed(tmp_path, monkeypatch, capsys):
    # A program with no tests must not run just to be scanned.
    write(tmp_path, "a.mt", 'print("must not run")\nlet x = nope_undefined\n')
    monkeypatch.chdir(tmp_path)
    assert cli._test_project() == 0
    captured = capsys.readouterr()
    assert "must not run" not in captured.out
    assert "no tests found" in captured.out


def test_tests_are_seeded_stably(tmp_path, monkeypatch, capsys):
    src = 'test "draws" {\n  print(sample(gauss(0, 1)))\n  assert true\n}'
    write(tmp_path, "a.mt", src)
    monkeypatch.chdir(tmp_path)
    cli._test_project()
    capsys.readouterr()
    # The same test in a file with an unrelated edit keeps its draw, because
    # the seed comes from the test's name, not the file's contents.
    write(tmp_path, "a.mt", '# a new comment\n' + src.replace("assert true", "assert false"))
    cli._test_project()
    first = capsys.readouterr().err
    write(tmp_path, "a.mt", src.replace("assert true", "assert false"))
    cli._test_project()
    assert capsys.readouterr().err.split("|")[-1] == first.split("|")[-1]


def test_a_case_binds_a_plain_variable(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "sizes" for n in [1, 2] {\n  assert n > 0\n}')
    monkeypatch.chdir(tmp_path)

    assert cli._test_project() == 0
    assert "2 passed" in capsys.readouterr().out


def test_a_test_that_fails_in_a_way_monty_does_not_model(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        "fn deep(n: num) -> num {\n  return deep(n + 1)\n}\n"
        'test "deep" {\n  assert deep(1) > 0\n}',
    )
    monkeypatch.chdir(tmp_path)

    assert cli._test_project() == 1
    assert "recursion" in capsys.readouterr().err


def test_a_filter_that_names_a_test_skips_the_doc_examples(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        "## Adds one.\n##\n##   inc(1)  #=> 2\n"
        "fn inc(n: num) -> num {\n  return n + 1\n}\n"
        'test "keep" {\n  assert true\n}',
    )
    monkeypatch.chdir(tmp_path)

    assert cli._test_project("keep") == 0
    assert "1 passed" in capsys.readouterr().out


def test_a_doc_example_that_does_not_run(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", "## A note.\n##\n##   nope  #=> 1\nlet x = 1\n")
    monkeypatch.chdir(tmp_path)

    assert cli._test_project() == 1
    assert "unknown name 'nope'" in capsys.readouterr().err


def test_a_doc_example_that_fails_in_a_way_monty_does_not_model(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "a.mt",
        "## Recurses.\n##\n##   deep(1)  #=> 1\n"
        "fn deep(n: num) -> num {\n  return deep(n + 1)\n}\n",
    )
    monkeypatch.chdir(tmp_path)

    assert cli._test_project() == 1
    assert "recursion" in capsys.readouterr().err


# formatting


def test_test_blocks_format():
    src = (
        'test "adds" {\n'
        "  assert 1 + 1 == 2\n"
        "}\n"
        "\n"
        'test "fails" {\n'
        "  assert fails {\n"
        '    json_text("{")\n'
        "  }\n"
        "}\n"
    )
    assert format_source(src) == src


def test_hooks_format():
    src = "before {\n  let a = 1\n}\n\nafter {\n  print(a)\n}\n"
    assert format_source(src) == src


def test_long_case_tables_break_one_per_line():
    src = (
        'test "adds" for {alpha, beta, gamma} in ['
        "{alpha: 1, beta: 2, gamma: 3}, {alpha: 4, beta: 5, gamma: 9}] {\n"
        "  assert alpha + beta == gamma\n"
        "}\n"
    )
    out = format_source(src)
    assert "in [\n" in out
    assert "  {alpha: 1, beta: 2, gamma: 3},\n" in out
    assert format_source(out) == out


# live colour output


def test_live_grid_marks_passes_green(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "one" {\n  assert true\n}\ntest "two" {\n  assert true\n}')
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("NO_COLOR", raising=False)
    monkeypatch.setenv("MONTY_COLOR", "1")
    assert cli._test_project() == 0
    out = capsys.readouterr().out
    assert out.count("\x1b[32m●\x1b[0m") == 2
    assert "a.mt" in out
    assert "\x1b[1m\x1b[32m2 passed\x1b[0m" in out


def test_live_grid_marks_failures_red_and_details_follow(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "good" {\n  assert true\n}\ntest "bad" {\n  assert 1 == 2\n}')
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("NO_COLOR", raising=False)
    monkeypatch.setenv("MONTY_COLOR", "1")
    assert cli._test_project() == 1
    out = capsys.readouterr().out
    assert "\x1b[31m✗\x1b[0m" in out
    assert "a.mt :: bad" in out
    assert "left:  1" in out
    assert "\x1b[1m\x1b[31m1 passed, 1 failed\x1b[0m" in out
    # The grid comes first, the details after, the summary last.
    assert out.index("1 failed\x1b[0m\n") < out.index(":: bad")
    assert out.index(":: bad") < out.index("1 passed, 1 failed")


def test_live_grid_names_a_file_that_did_not_run(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "fine" {\n  assert true\n}')
    write(tmp_path, "broken.mt", "let = nope")
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("NO_COLOR", raising=False)
    monkeypatch.setenv("MONTY_COLOR", "1")
    assert cli._test_project() == 1
    out = capsys.readouterr().out
    assert "did not run" in out
    assert "broken.mt" in out


def test_no_color_wins_over_monty_color(tmp_path, monkeypatch, capsys):
    write(tmp_path, "a.mt", 'test "one" {\n  assert true\n}')
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("MONTY_COLOR", "1")
    monkeypatch.setenv("NO_COLOR", "1")
    assert cli._test_project() == 0
    assert "\x1b[" not in capsys.readouterr().out
