import pytest

from monty import cli
from monty.repl import repl


def test_no_args_starts_repl(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "repl", lambda: called.append(True))

    cli.main([])

    assert called == [True]


def test_repl_command_starts_repl(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "repl", lambda: called.append(True))

    cli.main(["repl"])

    assert called == [True]


def test_repl_uses_monty_presentation_by_default(monkeypatch, capsys):
    responses = iter(['{ok: true, name: "car", time: 90s}'])

    def read_line(_prompt):
        try:
            return next(responses)
        except StopIteration:
            raise EOFError from None

    monkeypatch.setattr("builtins.input", read_line)

    repl()

    output = capsys.readouterr().out
    assert '{ok: true, name: "car", time: 1m30s}' in output
    assert "True" not in output


def test_run_command_runs_file(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "run_file", called.append)

    cli.main(["run", "example.mt"])

    assert called == ["example.mt"]


def test_run_displays_trailing_value_with_monty_presentation(tmp_path, capsys):
    source = tmp_path / "value.mt"
    source.write_text('{ok: true, time: 90s}\n')

    cli.main(["run", str(source)])

    assert capsys.readouterr().out == "{ok: true, time: 1m30s}\n"


def test_bare_file_remains_supported(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "run_file", called.append)

    cli.main(["example.mt"])

    assert called == ["example.mt"]


@pytest.mark.parametrize(
    "args",
    [
        ["repl", "extra"],
        ["run"],
        ["run", "one", "two"],
        ["fmt", "file.mt"],
        ["lint", "file.mt"],
        ["notebook"],
        ["export"],
    ],
)
def test_invalid_command_arguments_exit_with_usage(args, capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(args)

    assert exc.value.code == 2
    assert "error:" in capsys.readouterr().err


def test_help_lists_commands(capsys):
    cli.main(["--help"])

    output = capsys.readouterr().out
    assert "monty repl" not in output
    assert "repl" in output
    assert "run <file.mt>" in output
    assert "fmt" in output
    assert "lint" in output
    assert "notebook <file>" in output
    assert "export <file>" in output
    assert "setup" in output


def test_fmt_formats_every_monty_file(monkeypatch, tmp_path, capsys):
    source = tmp_path / "example.mt"
    source.write_text('let   answer=choice([1,2,3])# result\n')
    nested = tmp_path / "examples" / "nested.mt"
    nested.parent.mkdir()
    nested.write_text("if true{print(\"yes\")}\n")
    ignored = tmp_path / ".hidden" / "ignored.mt"
    ignored.parent.mkdir()
    ignored.write_text("let x=1")
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit) as exc:
        cli.main(["fmt"])

    assert exc.value.code == 0
    assert source.read_text() == 'let answer = choice([1, 2, 3])  # result\n'
    assert nested.read_text() == 'if true {\n  print("yes")\n}\n'
    assert ignored.read_text() == "let x=1"
    assert "example.mt" in capsys.readouterr().out


def test_lint_checks_without_running(monkeypatch, tmp_path, capsys):
    source = tmp_path / "bad.mt"
    source.write_text('print(unknown_name)\n')
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit) as exc:
        cli.main(["lint"])

    assert exc.value.code == 1
    assert "bad.mt:1:7: error: unknown name 'unknown_name'" in capsys.readouterr().err


def test_notebook_command_opens_file(monkeypatch):
    called = []
    monkeypatch.setattr("monty.notebook.serve_notebook", called.append)

    cli.main(["notebook", "analysis.mt"])

    assert called == ["analysis.mt"]


def test_export_command_writes_html(monkeypatch, capsys):
    monkeypatch.setattr("monty.notebook.export_notebook", lambda path: path + ".html")

    cli.main(["export", "analysis.mt"])

    assert capsys.readouterr().out == "analysis.mt.html\n"


# inline evaluation


def test_eval_prints_the_trailing_value(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", "1 + 2"])
    assert exc.value.code == 0
    assert capsys.readouterr().out == "3\n"


def test_eval_auto_imports_packages_on_the_search_path(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", "std.collect(std.counting(1).take(2))"])
    assert exc.value.code == 0
    assert capsys.readouterr().out == "[1, 2]\n"


def test_eval_reports_errors_on_stderr(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", "nope"])
    assert exc.value.code == 1
    assert "unknown name 'nope'" in capsys.readouterr().err


def test_stdin_runs_a_program(capsys, monkeypatch):
    import io

    monkeypatch.setattr("sys.stdin", io.StringIO("let x = 2\nx * 3"))
    with pytest.raises(SystemExit) as exc:
        cli.main(["-"])
    assert exc.value.code == 0
    assert capsys.readouterr().out == "6\n"


def test_files_keep_their_imports_explicit(tmp_path):
    from monty.errors import MontyError
    from monty.interp import Interpreter

    path = tmp_path / "a.mt"
    path.write_text("std.first([1])\n")
    with pytest.raises(MontyError, match="unknown name"):
        Interpreter(path=path).run(path.read_text())


def test_a_shebang_line_is_a_comment(capsys, tmp_path, monkeypatch):
    path = tmp_path / "tool.mt"
    path.write_text("#!/usr/bin/env monty\nprint(2 + 2)\n")
    cli.main([str(path)])
    assert capsys.readouterr().out == "4\n"


def test_lint_json_lists_findings(tmp_path, monkeypatch, capsys):
    (tmp_path / "bad.mt").write_text("let x = nope\n")
    monkeypatch.chdir(tmp_path)
    with pytest.raises(SystemExit) as exc:
        cli.main(["lint", "--json"])
    assert exc.value.code == 1
    import json

    findings = json.loads(capsys.readouterr().out)
    assert findings[0]["path"] == "bad.mt"
    assert "unknown name" in findings[0]["message"]


def test_lint_json_is_empty_on_a_clean_tree(tmp_path, monkeypatch, capsys):
    (tmp_path / "good.mt").write_text("let x = 1\n")
    monkeypatch.chdir(tmp_path)
    with pytest.raises(SystemExit) as exc:
        cli.main(["lint", "--json"])
    assert exc.value.code == 0
    assert capsys.readouterr().out.strip() == "[]"


# the error boundary and DX fixes


def test_interrupt_and_pipe_exit_quietly():
    import signal
    import subprocess
    import sys as system
    import time

    monty = [system.executable, "-m", "monty.cli"]
    p = subprocess.Popen(monty + ["-e", "let x = 0\nwhile true { x = x + 1 }"],
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    time.sleep(0.8)
    p.send_signal(signal.SIGINT)
    _, err = p.communicate(timeout=10)
    assert p.returncode == 130
    assert "Traceback" not in err

    p = subprocess.Popen(monty + ["-e", "for i in range(100000) { print(i) }"],
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    p.stdout.read(10)
    p.stdout.close()
    p.wait(timeout=10)
    err = p.stderr.read()
    assert p.returncode == 141
    assert "Traceback" not in err


def test_host_errors_render_as_one_line(tmp_path, capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["run", str(tmp_path)])
    assert exc.value.code == 1
    err = capsys.readouterr().err
    assert "is a directory" in err
    assert "Traceback" not in err


def test_mistyped_subcommand_suggests_the_nearest(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["tets"])
    assert exc.value.code == 1
    err = capsys.readouterr().err
    assert "no such command or file 'tets'" in err
    assert "try: monty test" in err


def test_fmt_check_lists_without_writing(tmp_path, monkeypatch, capsys):
    target = tmp_path / "messy.mt"
    target.write_text("let x   =   1\n")
    monkeypatch.chdir(tmp_path)
    with pytest.raises(SystemExit) as exc:
        cli.main(["fmt", "--check"])
    assert exc.value.code == 1
    assert "messy.mt" in capsys.readouterr().out
    assert target.read_text() == "let x   =   1\n"


def test_test_filter_isolates_files(tmp_path, monkeypatch, capsys):
    (tmp_path / "alpha.mt").write_text('test "a" { assert true }\n')
    (tmp_path / "beta.mt").write_text(
        'use "sys"\nlet done = sys.write("effect.txt", "ran")\ntest "b" { assert true }\n'
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project("alpha") == 0
    assert not (tmp_path / "effect.txt").exists()
    assert "1 passed" in capsys.readouterr().out


def test_failing_case_table_keeps_other_passes(tmp_path, monkeypatch, capsys):
    (tmp_path / "t.mt").write_text(
        'test "fine" { assert true }\ntest "cases" for n in [1 / 0] { assert n > 0 }\n'
    )
    monkeypatch.chdir(tmp_path)
    assert cli._test_project(None) == 1
    captured = capsys.readouterr()
    assert "1 passed, 1 failed" in captured.out
    assert "division by zero" in captured.err


# the interactive REPL's completion, highlighting and exits


def test_highlight_colours_keywords_literals_and_comments():
    from monty.repl import RESET, highlight

    painted = highlight('let d = gauss(10, 2)  # note "quoted"')
    assert "\x1b[35mlet\x1b[0m" in painted
    assert "\x1b[36m10\x1b[0m" in painted
    assert '\x1b[2m# note "quoted"\x1b[0m' in painted
    assert highlight("plain + words") == "plain + words"
    inside = highlight('let s = "has # inside"')
    assert '\x1b[32m"has # inside"\x1b[0m' in inside
    assert RESET in inside


def test_completion_offers_scope_keywords_and_members():
    from monty.interp import Interpreter
    from monty.repl import completion_candidates

    interpreter = Interpreter()
    interpreter.run("let crowd = 1", autouse=True)
    interpreter.run("std.first([1])", autouse=True)
    interpreter.run('let receipt = {vendor: "a", total: 2}')
    assert "crowd" in completion_candidates("cr", "cr", interpreter)
    assert "match" in completion_candidates("mat", "mat", interpreter)
    assert completion_candidates("sp", '"a,b".sp', interpreter) == ["split"]
    assert "collect" in completion_candidates("", "std.", interpreter)
    assert completion_candidates("", "receipt.", interpreter) == ["total", "vendor"]
    assert "_hidden" not in completion_candidates("", "", interpreter)


def test_piped_repl_stays_plain(capsys, monkeypatch):
    import io

    monkeypatch.setattr("sys.stdin", io.StringIO("let x = 2\nx + 1\n"))
    from monty import repl as repl_module

    repl_module.repl()
    out = capsys.readouterr().out
    assert "3" in out
    assert "\x1b[" not in out


def test_double_interrupt_leaves_the_repl(capsys, monkeypatch):
    from monty import repl as repl_module

    prompts = []

    def fake_input(prompt):
        prompts.append(prompt)
        if len(prompts) == 1:
            return "let x = 1"
        raise KeyboardInterrupt

    monkeypatch.setattr("builtins.input", fake_input)
    repl_module.repl()
    out = capsys.readouterr().out
    assert "press ctrl-c again" in out
    assert len(prompts) == 3  # an entry, then the two interrupts


def test_one_interrupt_only_clears_the_buffer(capsys, monkeypatch):
    from monty import repl as repl_module

    feed = iter(["let a = [1,", KeyboardInterrupt, "2 + 2", EOFError])

    def fake_input(prompt):
        step = next(feed)
        if isinstance(step, str):
            return step
        raise step

    monkeypatch.setattr("builtins.input", fake_input)
    repl_module.repl()
    out = capsys.readouterr().out
    assert "4" in out  # the session survived the interrupt
    assert "press ctrl-c again" not in out  # a non-empty buffer just clears
