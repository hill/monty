import pytest

from monty import cli, mttest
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
    monkeypatch.setattr(
        "monty.notebook.export_notebook", lambda path, output=None: output or path + ".html"
    )

    cli.main(["export", "analysis.mt"])
    cli.main(["export", "analysis.mt", "-o", "chosen.html"])

    assert capsys.readouterr().out == "analysis.mt.html\nchosen.html\n"


# inline evaluation


def test_eval_prints_the_trailing_value(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", "1 + 2"])
    assert exc.value.code == 0
    assert capsys.readouterr().out == "3\n"


def test_eval_auto_imports_packages_on_the_search_path(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", 'sys.md5("abc")'])
    assert exc.value.code == 0
    assert capsys.readouterr().out == '"900150983cd24fb0d6963f7d28e17f72"\n'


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
    path.write_text("sys.cwd()\n")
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
    try:
        time.sleep(0.8)
        p.send_signal(signal.SIGINT)
        _, err = p.communicate(timeout=10)
    finally:
        # A shell's background job inherits an ignored interrupt.
        p.kill()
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
    assert mttest.test_project("alpha") == 0
    assert not (tmp_path / "effect.txt").exists()
    assert "1 passed" in capsys.readouterr().out


def test_failing_case_table_keeps_other_passes(tmp_path, monkeypatch, capsys):
    (tmp_path / "t.mt").write_text(
        'test "fine" { assert true }\ntest "cases" for n in [1 / 0] { assert n > 0 }\n'
    )
    monkeypatch.chdir(tmp_path)
    assert mttest.test_project(None) == 1
    captured = capsys.readouterr()
    assert "1 passed, 1 failed" in captured.out
    assert "division by zero" in captured.err


# every subcommand reaches its handler


@pytest.mark.parametrize(
    "args",
    [
        ["test", "one", "two"],
        ["session", "extra"],
        ["mcp", "extra"],
        ["-e"],
        ["doc"],
        ["doc", "one", "two"],
        ["kernel"],
        ["setup", "extra"],
    ],
)
def test_more_invalid_command_arguments_exit_with_usage(args, capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(args)

    assert exc.value.code == 2
    assert "error:" in capsys.readouterr().err


def test_test_command_passes_its_filter(monkeypatch):
    seen = []
    monkeypatch.setattr(mttest, "test_project", lambda pattern: seen.append(pattern) or 0)

    with pytest.raises(SystemExit) as exc:
        cli.main(["test", "alpha"])

    assert exc.value.code == 0
    assert seen == ["alpha"]


def test_session_command_serves_stdio(monkeypatch):
    called = []
    monkeypatch.setattr("monty.session.serve_session", lambda: called.append(True))

    cli.main(["session"])

    assert called == [True]


def test_mcp_command_serves_agents(monkeypatch):
    monkeypatch.setattr("monty.session.serve_mcp", lambda: 0)

    with pytest.raises(SystemExit) as exc:
        cli.main(["mcp"])

    assert exc.value.code == 0


def test_lsp_command_serves_an_editor(monkeypatch):
    pytest.importorskip("pygls")
    called = []
    monkeypatch.setattr("monty.lsp.main", lambda: called.append(True))

    cli.main(["lsp"])

    assert called == [True]


def test_kernel_command_serves_an_editor(monkeypatch):
    called = []
    monkeypatch.setattr("monty.kernel.serve_kernel", called.append)

    cli.main(["kernel", "analysis.mt"])

    assert called == ["analysis.mt"]


def test_doc_command_prints_a_file(tmp_path, capsys):
    path = tmp_path / "lib.mt"
    path.write_text("## Adds one.\nfn inc(n: num) -> num { return n + 1 }\n")

    with pytest.raises(SystemExit) as exc:
        cli.main(["doc", str(path)])

    assert exc.value.code == 0
    assert "fn inc(n: num) -> num" in capsys.readouterr().out


def test_setup_command_installs_dependencies(monkeypatch):
    monkeypatch.setattr("monty.setup.main", lambda: 0)

    with pytest.raises(SystemExit) as exc:
        cli.main(["setup"])

    assert exc.value.code == 0


def test_a_notebook_that_will_not_open_reports_one_line(monkeypatch, capsys):
    def refuse(_path):
        raise OSError("no such file")

    monkeypatch.setattr("monty.notebook.serve_notebook", refuse)

    with pytest.raises(SystemExit) as exc:
        cli.main(["notebook", "gone.mt"])

    assert exc.value.code == 1
    assert capsys.readouterr().err == "error: no such file\n"


# what happens when a file will not run


def test_a_missing_file_is_not_mistaken_for_a_command(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["gone.mt"])

    assert exc.value.code == 1
    err = capsys.readouterr().err
    assert "no such file 'gone.mt'" in err
    assert "try:" not in err


def test_a_word_that_resembles_no_command_gets_no_hint(capsys):
    with pytest.raises(SystemExit) as exc:
        cli.main(["zzzz"])

    assert exc.value.code == 1
    assert "no such file 'zzzz'" in capsys.readouterr().err


def test_a_file_that_cannot_be_read(monkeypatch, capsys):
    def refuse(_path):
        raise PermissionError

    monkeypatch.setattr(cli, "run_file", refuse)

    with pytest.raises(SystemExit) as exc:
        cli.main(["locked.mt"])

    assert exc.value.code == 1
    assert "permission denied" in capsys.readouterr().err


def test_a_program_error_renders_without_a_traceback(monkeypatch, capsys):
    from monty.errors import MontyError

    def refuse(_path):
        raise MontyError("bad program", 3)

    monkeypatch.setattr(cli, "run_file", refuse)

    with pytest.raises(SystemExit) as exc:
        cli.main(["broken.mt"])

    assert exc.value.code == 1
    err = capsys.readouterr().err
    assert "bad program" in err
    assert "Traceback" not in err


def test_an_interrupt_leaves_no_traceback(monkeypatch, capsys):
    def interrupt(_argv):
        raise KeyboardInterrupt

    monkeypatch.setattr(cli, "_dispatch", interrupt)

    with pytest.raises(SystemExit) as exc:
        cli.main([])

    assert exc.value.code == 130
    assert capsys.readouterr().err == ""


def test_a_monty_error_escaping_a_subcommand_still_renders(monkeypatch, capsys):
    from monty.errors import MontyError

    def refuse(_argv):
        raise MontyError("nothing parsed", 1)

    monkeypatch.setattr(cli, "_dispatch", refuse)

    with pytest.raises(SystemExit) as exc:
        cli.main([])

    assert exc.value.code == 1
    err = capsys.readouterr().err
    assert "nothing parsed" in err
    assert "Traceback" not in err


def test_a_host_error_is_one_line_unless_debugging(monkeypatch, capsys):
    def boom(_argv):
        raise RuntimeError("something gave way")

    monkeypatch.setattr(cli, "_dispatch", boom)

    with pytest.raises(SystemExit) as exc:
        cli.main([])
    assert exc.value.code == 1
    assert capsys.readouterr().err == "error: something gave way\n"

    monkeypatch.setenv("MONTY_DEBUG", "1")
    with pytest.raises(RuntimeError):
        cli.main([])


# the interactive REPL's completion, highlighting and exits


def test_spans_mark_keywords_literals_and_comments():
    from monty.repl import TOKEN_COLORS, spans

    def painted(line):
        return {line[start:end]: colour for start, end, colour in spans(line)}

    marked = painted('let d = gauss(10, 2)  # note "quoted"')
    assert marked["let"] == TOKEN_COLORS["keyword"]
    assert marked["10"] == TOKEN_COLORS["number"]
    assert marked['# note "quoted"'] == TOKEN_COLORS["comment"]
    assert spans("plain + words") == []
    # The # inside the string stays part of the string, not a comment.
    assert painted('let s = "has # inside"')['"has # inside"'] == TOKEN_COLORS["string"]


def test_completion_offers_scope_keywords_and_members():
    from monty.interp import Interpreter
    from monty.repl import completion_candidates

    interpreter = Interpreter()
    interpreter.run("let crowd = 1", autouse=True)
    interpreter.run("sys.cwd()", autouse=True)
    interpreter.run('let receipt = {vendor: "a", total: 2}')
    assert "crowd" in completion_candidates("cr", "cr", interpreter)
    assert "match" in completion_candidates("mat", "mat", interpreter)
    assert completion_candidates("sp", '"a,b".sp', interpreter) == ["split"]
    assert "cwd" in completion_candidates("", "sys.", interpreter)
    members = completion_candidates("", "receipt.", interpreter)
    assert {"total", "vendor"} <= set(members)
    assert "crowd" not in members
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
