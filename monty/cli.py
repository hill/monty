import sys
from pathlib import Path

from .cells import notebook_errors, parse_notebook
from .check import Checker
from .errors import MontyError
from .format import format_source
from .interp import run_file
from .parser import parse
from .repl import repl


def _print_help():
    print("usage: monty <command> [args]")
    print()
    print("commands:")
    print("  repl              start the interactive interpreter")
    print("  run <file.mt>     run a monty program")
    print("  fmt [--check]      format all monty files, or list what would change")
    print("  lint [--json]     check all monty files in the current project")
    print("  test [filter]     run the test blocks in all monty files")
    print("  doc [--json] <t>  print a file or package's public names and docs")
    print("  -e '<code>'       evaluate inline monty and print the trailing value")
    print("  -                 run a program from stdin")
    print("  session           stateful eval, JSON lines over stdio")
    print("  mcp               serve eval and Mentat tools over MCP")
    print("  mentat [root]     static analysis, JSON lines over stdio")
    print("  ask <json> [root] make one static Mentat query")
    print("  diff <a> <b>      compare checked definitions")
    print("  notebook <file>   open a reactive, local monty notebook")
    print("  export <file>     render a monty notebook to HTML")
    print("  kernel <file>     serve a notebook kernel over stdio for editors")
    print("  setup             install optional media dependencies")
    print()
    print("For compatibility, `monty` starts the REPL and `monty <file.mt>` runs a file.")


def _project_files() -> list[Path]:
    ignored = {"build", "dist", "node_modules", "__pycache__"}
    return sorted(
        path
        for path in Path(".").rglob("*.mt")
        if not any(part.startswith(".") or part in ignored for part in path.parts)
    )


def _format_project(check_only: bool = False) -> int:
    rendered = []
    try:
        for path in _project_files():
            source = path.read_text()
            rendered.append((path, source, format_source(source)))
    except (MontyError, OSError) as error:
        path_text = f"{path}: " if "path" in locals() else ""
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"{path_text}{message}", file=sys.stderr)
        return 1

    changed = [(path, formatted) for path, source, formatted in rendered if source != formatted]
    if check_only:
        for path, _ in changed:
            print(path)
        return int(bool(changed))
    import tempfile

    for path, formatted in changed:
        # Write beside the file and swap, so a kill never tears a source file.
        with tempfile.NamedTemporaryFile(
            "w", dir=path.parent, prefix=f".{path.name}.", delete=False
        ) as handle:
            handle.write(formatted)
        Path(handle.name).replace(path)
        print(path)
    return 0


def _doctests(stmts) -> list[tuple[str, str, int]]:
    """(expression, expected presentation, line) for every #=> doc example."""
    from .docs import doctests_of

    return [
        (d.expression, d.expected, d.line) for stmt in stmts for d in doctests_of(stmt)
    ]


def _eval(code: str) -> int:
    """Run inline monty as the REPL would, one process, one answer."""
    from .display import render
    from .interp import Interpreter

    interpreter = Interpreter(path=Path.cwd() / "-")
    try:
        result = interpreter.run(code, autouse=True)
    except MontyError as error:
        print(error.render(), file=sys.stderr)
        return 1
    if result is not None:
        print(render(result).text)
    return 0


def _doc_file(path: Path) -> int:
    """The plain-text rendering. Signatures come from `docs.signature`, the
    same function `--json` uses, so the two can never drift apart."""
    from .docs import entries

    try:
        found = entries(path.read_text())
    except (MontyError, OSError) as error:
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"{path}: {message}", file=sys.stderr)
        return 1
    for first, entry in enumerate(found):
        if first:
            print()
        print(entry.signature)
        if entry.doc:
            for line in entry.doc.split("\n"):
                print(f"  {line}" if line else "")
    return 0


def _doc_json(target: str) -> int:
    """Structured docs for a file or a package, for anything that renders
    them somewhere other than a terminal."""
    import json
    from dataclasses import asdict

    from . import docs

    path = Path(target)
    try:
        if path.is_file():
            payload = {
                "name": path.stem,
                "path": str(path),
                "files": [path.name],
                "entries": [
                    asdict(e) for e in docs.entries(path.read_text(), file=path.name)
                ],
                "summary": "",
                "uses": [],
                "native": False,
            }
        else:
            payload = docs.to_json(docs.package(target))
    except (MontyError, OSError) as error:
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"{target}: {message}", file=sys.stderr)
        return 1
    print(json.dumps(payload, indent=2))
    return 0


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
            self.report(display, False)

    def note_fail(self, display: str, message: str, output: str = "") -> None:
        self.failures.append((display, message, output))
        if self.report:
            self.report(display, True)


def _selected(path: Path, pattern: str, stmts, doctests) -> bool:
    """Whether a filtered run should execute this file at all. A filter
    that names only a parameterized case value still needs its file or
    test name to appear in the pattern's text."""
    from . import ast as A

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
    import hashlib

    from . import dist as D

    digest = hashlib.sha256(f"{path}\0{display}".encode()).hexdigest()
    D.set_seed(int(digest[:16], 16))


def _cases_of(interpreter, node, tally: _Tally) -> list:
    """(display name, value) for every case of one test, or nothing when
    the case table itself will not evaluate."""
    from .values import pretty

    if node.cases is None:
        return [(node.name, None)]
    try:
        values = interpreter.eval(node.cases, interpreter.globals)
    except MontyError as error:
        tally.note_fail(node.name, error.render())
        return []
    return [(f"{node.name} {pretty(value)}", value) for value in values]


def _run_test_case(interpreter, path: Path, node, display: str, value, tally: _Tally) -> None:
    from contextlib import redirect_stdout
    from io import StringIO

    from .interp import Env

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
    from contextlib import redirect_stdout
    from io import StringIO

    from .values import pretty_block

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


def _run_tests(path: Path, pattern: str | None, report=None) -> tuple[list, list]:
    """Run one file's test blocks. Returns (passed names, failures), where a
    failure is (display name, message, captured output). report, when given,
    hears (display, failed) the moment each test settles, for live output."""
    from contextlib import redirect_stdout
    from io import StringIO

    from . import ast as A
    from .interp import Interpreter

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


GREEN, RED, CYAN, DIM, BOLD, RESET = (
    "\x1b[32m", "\x1b[31m", "\x1b[36m", "\x1b[2m", "\x1b[1m", "\x1b[0m",
)


def _colour_enabled() -> bool:
    """Live coloured test output. On for a terminal, forced by MONTY_COLOR=1,
    killed by NO_COLOR, and off for pipes so captured output stays plain."""
    import os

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
    files = _project_files()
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

        def report(display, failed):
            begin()
            print(f"{RED}✗{RESET}" if failed else f"{GREEN}●{RESET}", end="", flush=True)

        return state, begin, report

    for path in files:
        state, begin_row, report = row_for(str(path))
        try:
            passed, failures = _run_tests(path, pattern, report=report)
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


def _test_project(pattern: str | None = None) -> int:
    if _colour_enabled():
        return _test_project_live(pattern)
    total_passed, total_failed = 0, 0
    tallies = []
    for path in _project_files():
        try:
            passed, failures = _run_tests(path, pattern)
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


def _lint_project(as_json: bool = False) -> int:
    import json

    findings = []
    for path in _project_files():
        try:
            source = path.read_text()
            document = parse_notebook(source)
            for message in notebook_errors(document):
                findings.append(
                    {"path": str(path), "line": 0, "col": 0, "message": message, "hint": None}
                )
            result = Checker(path=path).check_program(parse(source))
        except (MontyError, OSError) as error:
            if isinstance(error, MontyError):
                findings.append(
                    {
                        "path": str(path),
                        "line": error.line or 0,
                        "col": 0,
                        "message": error.message,
                        "hint": error.hint,
                    }
                )
            else:
                findings.append(
                    {"path": str(path), "line": 0, "col": 0, "message": str(error), "hint": None}
                )
            continue
        for d in result.diags:
            findings.append(
                {"path": str(path), "line": d.line, "col": d.col, "message": d.message, "hint": d.hint}
            )
        for hole in result.holes:
            findings.append(
                {
                    "path": str(path),
                    "line": hole.node.line,
                    "col": hole.node.col,
                    "message": "typed hole remains in the program",
                    "hint": "ask `monty mentat` what fits here",
                }
            )
    if as_json:
        print(json.dumps(findings))
        return int(bool(findings))
    for finding in findings:
        where = finding["path"]
        if finding["line"]:
            where += f":{finding['line']}"
            if finding["col"]:
                where += f":{finding['col']}"
        print(f"{where}: error: {finding['message']}", file=sys.stderr)
        if finding["hint"]:
            print(f"  try: {finding['hint']}", file=sys.stderr)
    return int(bool(findings))


COMMANDS = [
    "repl", "run", "fmt", "lint", "test", "doc", "session", "mcp", "mentat", "ask",
    "diff",
    "notebook", "export", "kernel", "setup",
]


def _refuse(usage: str):
    print(f"error: {usage}", file=sys.stderr)
    sys.exit(2)


def _exact(args: list, count: int, usage: str) -> None:
    if len(args) != count:
        _refuse(usage)


def _no_such_file(path: str) -> None:
    """A mistyped subcommand arrives here as a missing file. Only a bare
    word could have been meant as a command, so only a bare word is
    measured against the command list."""
    import difflib

    hint = None
    if "/" not in path and "." not in path:
        close = difflib.get_close_matches(path, COMMANDS, n=1)
        if close:
            hint = f"monty {close[0]}"
    message = f"error: no such command or file {path!r}" if hint else f"error: no such file {path!r}"
    print(message, file=sys.stderr)
    if hint:
        print(f"  try: {hint}", file=sys.stderr)
    sys.exit(1)


def _run_path(path: str) -> None:
    try:
        run_file(path)
    except MontyError as e:
        print(e.render(), file=sys.stderr)
        sys.exit(1)
    except FileNotFoundError:
        _no_such_file(path)
    except IsADirectoryError:
        print(f"error: {path!r} is a directory, not a monty file", file=sys.stderr)
        sys.exit(1)
    except PermissionError:
        print(f"error: cannot read {path!r}: permission denied", file=sys.stderr)
        sys.exit(1)


def _cmd_repl(args: list) -> None:
    """A bare `monty repl` starts the REPL before the table is reached, so
    anything arriving here carries arguments the REPL has no use for."""
    _refuse("`monty repl` takes no arguments")


def _cmd_run(args: list) -> None:
    _exact(args, 2, "usage: monty run <file.mt>")
    _run_path(args[1])


def _cmd_test(args: list) -> None:
    if len(args) > 2:
        _refuse("usage: monty test [filter]")
    sys.exit(_test_project(args[1] if len(args) == 2 else None))


def _cmd_session(args: list) -> None:
    _exact(args, 1, "`monty session` takes no arguments")
    from .session import serve_session

    serve_session()


def _cmd_mcp(args: list) -> None:
    _exact(args, 1, "`monty mcp` takes no arguments")
    from .session import serve_mcp

    sys.exit(serve_mcp())


def _cmd_mentat(args: list) -> None:
    if len(args) > 2:
        _refuse("usage: monty mentat [root]")
    from .mentat import serve_mentat

    sys.exit(serve_mentat(args[1] if len(args) == 2 else "."))


def _cmd_ask(args: list) -> None:
    if len(args) not in (2, 3):
        _refuse("usage: monty ask '<json>' [root]")
    import json

    from .mentat import Mentat

    try:
        request = json.loads(args[1])
    except json.JSONDecodeError as error:
        reply = Mentat._error("malformed-json", str(error))
    else:
        reply = Mentat(args[2] if len(args) == 3 else ".").ask(request)
    print(json.dumps(reply, separators=(",", ":"), ensure_ascii=False))
    sys.exit(0 if reply["ok"] else 1)


def _cmd_diff(args: list) -> None:
    if len(args) not in (3, 4) or (len(args) == 4 and args[3] != "--json"):
        _refuse("usage: monty diff <before.mt> <after.mt> [--json]")
    import json

    from .mentat import semantic_diff

    before, after = Path(args[1]), Path(args[2])
    try:
        result = semantic_diff(before.read_text(), after.read_text(), after)
    except (MontyError, OSError) as error:
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"error: {message}", file=sys.stderr)
        sys.exit(2)
    if len(args) == 4:
        print(json.dumps(result, separators=(",", ":"), ensure_ascii=False))
    else:
        for change in result["definitions"]:
            before_name = change["before"] or "<added>"
            after_name = change["after"] or "<removed>"
            print(f"{change['change']}: {before_name} -> {after_name}")
    sys.exit(1 if result["definitions"] else 0)


def _cmd_eval(args: list) -> None:
    _exact(args, 2, "usage: monty -e '<code>'")
    sys.exit(_eval(args[1]))


def _cmd_stdin(args: list) -> None:
    sys.exit(_eval(sys.stdin.read()))


def _cmd_doc(args: list) -> None:
    rest = [a for a in args[1:] if not a.startswith("-")]
    flags = [a for a in args[1:] if a.startswith("-")]
    if len(rest) != 1 or flags not in ([], ["--json"]):
        _refuse("usage: monty doc [--json] <file.mt|package>")
    if flags:
        sys.exit(_doc_json(rest[0]))
    sys.exit(_doc_file(Path(rest[0])))


def _cmd_lint(args: list) -> None:
    if args[1:] not in ([], ["--json"]):
        _refuse("usage: monty lint [--json]")
    sys.exit(_lint_project(as_json=args[1:] == ["--json"]))


def _cmd_fmt(args: list) -> None:
    if args[1:] not in ([], ["--check"]):
        _refuse("usage: monty fmt [--check]")
    sys.exit(_format_project(check_only=args[1:] == ["--check"]))


def _cmd_file_server(args: list) -> None:
    """notebook, export and kernel each take one file and fail the same
    way, so the file is opened once here rather than in three places."""
    _exact(args, 2, f"usage: monty {args[0]} <file.mt>")
    try:
        if args[0] == "notebook":
            from .notebook import serve_notebook

            serve_notebook(args[1])
        elif args[0] == "kernel":
            from .kernel import serve_kernel

            serve_kernel(args[1])
        else:
            from .notebook import export_notebook

            print(export_notebook(args[1]))
    except (MontyError, OSError) as error:
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"error: {message}", file=sys.stderr)
        sys.exit(1)


def _cmd_setup(args: list) -> None:
    _exact(args, 1, "`monty setup` takes no arguments")
    from .setup import main as setup_main

    sys.exit(setup_main())


HANDLERS = {
    "repl": _cmd_repl,
    "run": _cmd_run,
    "test": _cmd_test,
    "session": _cmd_session,
    "mcp": _cmd_mcp,
    "mentat": _cmd_mentat,
    "ask": _cmd_ask,
    "diff": _cmd_diff,
    "-e": _cmd_eval,
    "-": _cmd_stdin,
    "doc": _cmd_doc,
    "lint": _cmd_lint,
    "fmt": _cmd_fmt,
    "notebook": _cmd_file_server,
    "export": _cmd_file_server,
    "kernel": _cmd_file_server,
    "setup": _cmd_setup,
}


def main(argv=None):
    """One boundary for the whole CLI: monty errors render as one line,
    interrupts and closed pipes exit quietly, and only MONTY_DEBUG=1
    shows a host traceback."""
    import os

    try:
        _dispatch(argv)
    except KeyboardInterrupt:
        sys.exit(130)
    except BrokenPipeError:
        # The reader has gone; go quietly, and stop the shutdown flush
        # from raising the same error again.
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        sys.exit(141)
    except MontyError as error:
        print(error.render(), file=sys.stderr)
        sys.exit(1)
    except Exception as error:
        if os.environ.get("MONTY_DEBUG"):
            raise
        print(f"error: {error}", file=sys.stderr)
        sys.exit(1)


def _dispatch(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    if not args or args == ["repl"]:
        repl()
        return
    if args[0] in ("-h", "--help"):
        _print_help()
        return
    handler = HANDLERS.get(args[0])
    if handler is None:
        _run_path(args[0])
        return
    handler(args)


if __name__ == "__main__":
    main()
