"""The sys package: environment, paths and processes."""

import pytest


def test_env_reads_and_missing_defaults(run, monkeypatch):
    monkeypatch.setenv("MONTY_PROBE", "on")
    monkeypatch.delenv("MONTY_ABSENT", raising=False)
    assert run('use "sys"\nsys.env("MONTY_PROBE")') == "on"
    assert run('use "sys"\nsys.env("MONTY_ABSENT") ?? "off"') == "off"


def test_cwd_and_write(run, tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    assert run('use "sys"\nsys.cwd()') == str(tmp_path)
    run(f'use "sys"\nsys.write("{tmp_path}/note.txt", "hello")')
    assert (tmp_path / "note.txt").read_text() == "hello"


def test_sh_captures_output_and_exit_code(run):
    done = run('use "sys"\nsys.sh("echo hi; exit 3")')
    assert done["out"].strip() == "hi"
    assert done["code"] == 3


def test_sys_resolves_in_eval_without_a_use_line(capsys):
    from monty import cli

    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", 'sys.env("HOME") != missing'])
    assert exc.value.code == 0
    assert capsys.readouterr().out == "true\n"


def test_sys_calls_are_effectful_for_cells():
    from monty.cells import analyze_cell, parse_notebook

    document = parse_notebook('# %% one\nuse "sys"\nlet done = sys.sh("ls")\n')
    assert analyze_cell(document.cells[0]).effectful


def test_random_bytes_come_from_the_machine(run):
    out = run('use "sys"\nsys.random(16)')
    assert len(out) == 16
    assert all(0 <= b <= 255 and float(b).is_integer() for b in out)
    again = run('use "sys"\nsys.random(16)')
    assert out != again
