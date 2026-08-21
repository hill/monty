import pytest

from monty import cli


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


def test_run_command_runs_file(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "run_file", called.append)

    cli.main(["run", "example.monty"])

    assert called == ["example.monty"]


def test_bare_file_remains_supported(monkeypatch):
    called = []
    monkeypatch.setattr(cli, "run_file", called.append)

    cli.main(["example.monty"])

    assert called == ["example.monty"]


@pytest.mark.parametrize("args", [["repl", "extra"], ["run"], ["run", "one", "two"]])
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
    assert "setup" in output
