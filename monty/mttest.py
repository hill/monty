"""The runner behind `monty test`: test blocks, cases and doc examples.

A file is parsed before it is executed, so a program with no tests is never
run just to be scanned.
"""

import hashlib
import os
import sys
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path

from . import ast as A
from . import dist as D
from .analysis import project_files
from .docs import doctests_of
from .errors import MontyError
from .interp import Env, Interpreter
from .parser import parse
from .values import pretty, pretty_block

GREEN, RED, CYAN, DIM, BOLD, RESET = (
    "\x1b[32m", "\x1b[31m", "\x1b[36m", "\x1b[2m", "\x1b[1m", "\x1b[0m",
)


def _doctests(stmts) -> list[tuple[str, str, int]]:
    """(expression, expected presentation, line) for every #=> doc example."""
    return [(d.expression, d.expected, d.line) for stmt in stmts for d in doctests_of(stmt)]


class _Tally:
    """Where one file's outcomes land. report, when given, hears each test
    the moment it settles, so a live grid fills in as the file runs."""

    def __init__(self, report=None):
        self.report = report
        self.passed = []
        self.failures = []

    def note_pass(self, display: str) -> None:
        self.passed.append(display)
        if self.report:
            self.report(False)

    def note_fail(self, display: str, message: str, output: str = "") -> None:
        self.failures.append((display, message, output))
        if self.report:
            self.report(True)


def _selected(path: Path, pattern: str, stmts, doctests) -> bool:
    """Whether a filtered run should execute this file at all. A filter
    that names only a parameterized case value still needs its file or
    test name to appear in the pattern's text."""
    names = [stmt.name for stmt in stmts if isinstance(stmt, A.TestDef)]
    doc_names = [f"doc {expression}" for expression, _, _ in doctests]
    candidates = [f"{path}::{name}" for name in names + doc_names]
    return pattern in str(path) or any(
        pattern in candidate or name in pattern
        for candidate, name in zip(candidates, names + doc_names)
    )


def _seed_for(path: Path, display: str) -> None:
    """A stable per-test seed, derived from the name rather than the file's
    contents, so a test's samples survive unrelated edits."""
    digest = hashlib.sha256(f"{path}\0{display}".encode()).hexdigest()
    D.set_seed(int(digest[:16], 16))


def _cases_of(interpreter, node, tally: _Tally) -> list:
    """(display name, value) for every case of one test, or nothing when
    the case table itself will not evaluate."""
    if node.cases is None:
        return [(node.name, None)]
    try:
        values = interpreter.eval(node.cases, interpreter.globals)
    except MontyError as error:
        tally.note_fail(node.name, error.render())
        return []
    return [(f"{node.name} {pretty(value)}", value) for value in values]


def _run_test_case(interpreter, path: Path, node, display: str, value, tally: _Tally) -> None:
    _seed_for(path, display)
    env = Env(interpreter.globals)
    if value is not None:
        if node.pattern is not None:
            interpreter.destructure(node.pattern, value, env, node.line)
        else:
            env.declare(node.var, value)
    output = StringIO()
    befores = [b for kind, b in interpreter.hooks if kind == "before"]
    afters = [b for kind, b in interpreter.hooks if kind == "after"]
    try:
        with redirect_stdout(output):
            for hook in befores:
                interpreter.exec_block(hook, env)
            try:
                interpreter.exec_block(node.body, env)
            finally:
                # Teardown runs even when the body failed, so a handle a
                # before block opened is still released.
                for hook in afters:
                    interpreter.exec_block(hook, env)
    except MontyError as error:
        tally.note_fail(display, error.render(), output.getvalue())
    except Exception as error:  # noqa: BLE001 - a test is a boundary
        tally.note_fail(display, f"error: {error}", output.getvalue())
    else:
        tally.note_pass(display)


def _run_doctests(interpreter, path: Path, doctests, pattern: str | None, tally: _Tally) -> None:
    for expression, expected, line in doctests:
        display = f"doc {expression}"
        if pattern and pattern not in f"{path}::{display}":
            continue
        _seed_for(path, display)
        output = StringIO()
        try:
            with redirect_stdout(output):
                value = interpreter.run(expression)
            got = pretty_block(value)
            if got.strip() != expected:
                tally.note_fail(
                    display,
                    f"line {line}: expected {expected}\n    got      {got.strip()}",
                    output.getvalue(),
                )
            else:
                tally.note_pass(display)
        except MontyError as error:
            tally.note_fail(display, error.render(), output.getvalue())
        except Exception as error:  # noqa: BLE001 - a doctest is a boundary
            tally.note_fail(display, f"error: {error}", output.getvalue())


def run_tests(path: Path, pattern: str | None, report=None) -> tuple[list, list]:
    """Run one file's test blocks. Returns (passed names, failures), where a
    failure is (display name, message, captured output). report, when given,
    hears whether each test failed the moment it settles, for live output."""
    source = path.read_text()
    # Look before running: a file with no tests must not be executed at all,
    # or `monty test` would run every program in the tree as a side effect.
    stmts = parse(source)
    doctests = _doctests(stmts)
    if not doctests and not any(isinstance(stmt, A.TestDef) for stmt in stmts):
        return [], []
    if pattern and not _selected(path, pattern, stmts, doctests):
        return [], []

    interpreter = Interpreter(path=path)
    interpreter.collect_tests = []
    with redirect_stdout(StringIO()):
        interpreter.run(source)

    tally = _Tally(report)
    for node in interpreter.collect_tests:
        for display, value in _cases_of(interpreter, node, tally):
            if pattern and pattern not in f"{path}::{display}":
                continue
            _run_test_case(interpreter, path, node, display, value, tally)
    _run_doctests(interpreter, path, doctests, pattern, tally)
    return tally.passed, tally.failures


def _colour_enabled() -> bool:
    """Live coloured test output. On for a terminal, forced by MONTY_COLOR=1,
    killed by NO_COLOR, and off for pipes so captured output stays plain."""
    if os.environ.get("NO_COLOR"):
        return False
    if os.environ.get("MONTY_COLOR"):
        return True
    return sys.stdout.isatty()


def _failure_body(message: str, output: str) -> None:
    for line in message.splitlines():
        if line.strip().startswith("try:"):
            print(f"    {CYAN}{line.strip()}{RESET}")
        else:
            print(f"    {line}")
    if output.strip():
        for line in output.rstrip().splitlines():
            print(f"    {DIM}| {line}{RESET}")


def _test_project_live(pattern: str | None) -> int:
    """One row per file, a cell per test, filled in as each test settles."""
    files = project_files()
    width = max((len(str(p)) for p in files), default=0)
    total_passed, total_failed = 0, 0
    test_failures = []  # (path, display, message, output)
    file_errors = []  # (path, message)
    rows = 0

    def row_for(label: str):
        state = {"started": False}

        def begin():
            if not state["started"]:
                print(f"  {label:<{width}}  ", end="", flush=True)
                state["started"] = True

        def report(failed):
            begin()
            print(f"{RED}✗{RESET}" if failed else f"{GREEN}●{RESET}", end="", flush=True)

        return state, begin, report

    for path in files:
        state, begin_row, report = row_for(str(path))
        try:
            passed, failures = run_tests(path, pattern, report=report)
        except KeyboardInterrupt:
            print(flush=True)
            raise
        except (MontyError, OSError) as error:
            message = error.render() if isinstance(error, MontyError) else str(error)
            begin_row()
            print(f"{RED}✗  did not run{RESET}")
            file_errors.append((path, message))
            total_failed += 1
            rows += 1
            continue
        if not state["started"]:
            continue
        rows += 1
        counts = f"  {DIM}{len(passed)}{RESET}"
        if failures:
            counts += f"  {RED}{len(failures)} failed{RESET}"
        print(counts)
        test_failures.extend((path, d, m, o) for d, m, o in failures)
        total_passed += len(passed)
        total_failed += len(failures)
    if not rows:
        print("no tests found")
        return 0
    if file_errors or test_failures:
        print()
        for path, message in file_errors:
            print(f"{RED}✗ {path} did not run{RESET}")
            _failure_body(message, "")
        for path, display, message, output in test_failures:
            print(f"{RED}✗ {path} :: {display}{RESET}")
            _failure_body(message, output)
    summary = f"{total_passed} passed"
    if total_failed:
        summary += f", {total_failed} failed"
    tint = RED if total_failed else GREEN
    print(f"\n{BOLD}{tint}{summary}{RESET}")
    return int(bool(total_failed))


def test_project(pattern: str | None = None) -> int:
    if _colour_enabled():
        return _test_project_live(pattern)
    total_passed, total_failed = 0, 0
    tallies = []
    for path in project_files():
        try:
            passed, failures = run_tests(path, pattern)
        except (MontyError, OSError) as error:
            message = error.render() if isinstance(error, MontyError) else str(error)
            print(f"{path}: {message}", file=sys.stderr)
            total_failed += 1
            continue
        if not passed and not failures:
            continue
        for display, message, output in failures:
            print(f"{path}: {display}", file=sys.stderr)
            for line in message.splitlines():
                print(f"    {line}", file=sys.stderr)
            if output.strip():
                for line in output.rstrip().splitlines():
                    print(f"    | {line}", file=sys.stderr)
        tallies.append((str(path), len(passed), len(failures)))
        total_passed += len(passed)
        total_failed += len(failures)
    if not tallies:
        if total_failed:
            return 1
        print("no tests found")
        return 0
    width = max(len(name) for name, _, _ in tallies)
    for name, passed_count, failed_count in tallies:
        line = f"  {name:<{width}}  {passed_count:3d}"
        if failed_count:
            line += f"  {failed_count} FAILED"
        print(line)
    summary = f"{total_passed} passed"
    if total_failed:
        summary += f", {total_failed} failed"
    print(f"\n{summary}")
    return int(bool(total_failed))
