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

    cli.main(["run", "example.monty"])

    assert called == ["example.monty"]


def test_run_displays_trailing_value_with_monty_presentation(tmp_path, capsys):
    source = tmp_path / "value.monty"
    source.write_text('{ok: true, time: 90s}\n')

    cli.main(["run", str(source)])

    assert capsys.readouterr().out == "{ok: true, time: 1m30s}\n"


def test_bare_file_remains_supported(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "run_file", called.append)

    cli.main(["example.monty"])

    assert called == ["example.monty"]


@pytest.mark.parametrize(
    "args",
    [
        ["repl", "extra"],
        ["run"],
        ["run", "one", "two"],
        ["fmt", "file.monty"],
        ["lint", "file.monty"],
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
    assert "run <file.monty>" in output
    assert "fmt" in output
    assert "lint" in output
    assert "notebook <file>" in output
    assert "export <file>" in output
    assert "setup" in output


def test_fmt_formats_every_monty_file(monkeypatch, tmp_path, capsys):
    source = tmp_path / "example.monty"
    source.write_text('let   answer=choice([1,2,3])# result\n')
    nested = tmp_path / "examples" / "nested.monty"
    nested.parent.mkdir()
    nested.write_text("if true{print(\"yes\")}\n")
    ignored = tmp_path / ".hidden" / "ignored.monty"
    ignored.parent.mkdir()
    ignored.write_text("let x=1")
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit) as exc:
        cli.main(["fmt"])

    assert exc.value.code == 0
    assert source.read_text() == 'let answer = choice([1, 2, 3])  # result\n'
    assert nested.read_text() == 'if true {\n  print("yes")\n}\n'
    assert ignored.read_text() == "let x=1"
    assert "example.monty" in capsys.readouterr().out


def test_lint_checks_without_running(monkeypatch, tmp_path, capsys):
    source = tmp_path / "bad.monty"
    source.write_text('print(unknown_name)\n')
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit) as exc:
        cli.main(["lint"])

    assert exc.value.code == 1
    assert "bad.monty:1:7: error: unknown name 'unknown_name'" in capsys.readouterr().err


def test_notebook_command_opens_file(monkeypatch):
    called = []
    monkeypatch.setattr("monty.notebook.serve_notebook", called.append)

    cli.main(["notebook", "analysis.monty"])

    assert called == ["analysis.monty"]


def test_export_command_writes_html(monkeypatch, capsys):
    monkeypatch.setattr("monty.notebook.export_notebook", lambda path: path + ".html")

    cli.main(["export", "analysis.monty"])

    assert capsys.readouterr().out == "analysis.monty.html\n"
