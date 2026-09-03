import sys
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path

from . import analysis
from .cells import notebook_errors, parse_notebook
from .errors import MontyError
from .format import format_source
from .interp import run_file
from .repl import repl


def _print_help():
    width = max(len(f"{name} {command.syntax}".strip()) for name, command in COMMANDS.items())
    print("usage: monty <command> [args]")
    print()
    print("commands:")
    for name, command in COMMANDS.items():
        print(f"  {f'{name} {command.syntax}'.strip():<{width}}  {command.summary}")
    print()
    print("For compatibility, `monty` starts the REPL and `monty <file.mt>` runs a file.")


def _format_project(check_only: bool = False) -> int:
    rendered = []
    path = None
    try:
        for path in analysis.project_files():
            source = path.read_text()
            rendered.append((path, source, format_source(source)))
    except (MontyError, OSError) as error:
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"{path}: {message}", file=sys.stderr)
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


def _eval(code: str) -> int:
    """Run inline monty as the REPL would, one process, one answer."""
    from .interp import Interpreter
    from .session import ENTRY_PATH, run_once

    interpreter = Interpreter(path=Path.cwd() / ENTRY_PATH)
    value, _printed, error = run_once(interpreter, code, capture=False)
    if error is not None:
        print(error, file=sys.stderr)
        return 1
    if value is not None:
        print(value)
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


def _lint_project(as_json: bool = False) -> int:
    import json

    findings = []
    for path in analysis.project_files():
        try:
            source = path.read_text()
            document = parse_notebook(source)
            # Analysed once and handed on, or every check that wants the
            # cells parses them again.
            for message in notebook_errors(document, document.analyses()):
                findings.append(
                    {"path": str(path), "line": 0, "col": 0, "message": message, "hint": None}
                )
            # A hole reports as an error here: a program with one cannot run.
            found = analysis.diagnostics(source, path)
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
        findings.extend(
            {
                "path": str(path),
                "line": diagnostic.line,
                "col": diagnostic.col,
                "message": diagnostic.message,
                "hint": diagnostic.hint,
            }
            for diagnostic in found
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


@dataclass(frozen=True)
class Command:
    """One subcommand. `syntax` is the only spelling of what it takes, so
    the help listing, the usage line and the argument check cannot drift
    apart."""

    syntax: str
    summary: str
    handler: Callable[[list, dict], None]
    positional: tuple[int, int] = (0, 0)
    flags: frozenset = field(default_factory=frozenset)
    options: frozenset = field(default_factory=frozenset)


class _BadArguments(Exception):
    pass


def _parse(
    args: list,
    *,
    positional: tuple[int, int] = (0, 0),
    flags: frozenset = frozenset(),
    options: frozenset = frozenset(),
) -> tuple[list, dict]:
    """(the positional arguments, the flags given) for one command.

    Only a declared flag reads as a flag, so `monty -e "-1 + 2"` still
    evaluates an expression. An option takes the argument after it as its
    value."""
    rest: list = []
    given: dict = {}
    pending = None
    for arg in args:
        if pending is not None:
            given[pending], pending = arg, None
        elif arg in options:
            pending = arg
        elif arg in flags:
            given[arg] = True
        else:
            rest.append(arg)
    low, high = positional
    if pending is not None or not low <= len(rest) <= high:
        raise _BadArguments
    return rest, given


def _refuse(usage: str):
    print(f"error: {usage}", file=sys.stderr)
    sys.exit(2)


def _no_such_file(path: str) -> None:
    """A mistyped subcommand arrives here as a missing file. Only a bare
    word could have been meant as a command, so only a bare word is
    measured against the command list."""
    import difflib

    hint = None
    if "/" not in path and "." not in path:
        close = difflib.get_close_matches(path, [n for n in COMMANDS if n.isalpha()], n=1)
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


def _open_file(work) -> None:
    """notebook, export and kernel each open one file and fail the same
    way, so the failure is written once here."""
    try:
        work()
    except (MontyError, OSError) as error:
        message = error.render() if isinstance(error, MontyError) else str(error)
        print(f"error: {message}", file=sys.stderr)
        sys.exit(1)


def _cmd_repl(_paths, _flags) -> None:
    repl()


def _cmd_run(paths, _flags) -> None:
    _run_path(paths[0])


def _cmd_test(paths, _flags) -> None:
    from .mttest import test_project

    sys.exit(test_project(paths[0] if paths else None))


def _cmd_session(_paths, _flags) -> None:
    from .session import serve_session

    serve_session()


def _cmd_mcp(_paths, _flags) -> None:
    from .session import serve_mcp

    sys.exit(serve_mcp())


def _cmd_lsp(_paths, _flags) -> None:
    from .lsp import main as lsp_main

    lsp_main()


def _cmd_mentat(paths, _flags) -> None:
    from .mentat import serve_mentat

    sys.exit(serve_mentat(paths[0] if paths else "."))


def _cmd_ask(paths, _flags) -> None:
    import json

    from .mentat import Mentat, error_reply

    try:
        request = json.loads(paths[0])
    except json.JSONDecodeError as error:
        reply = error_reply("malformed-json", str(error))
    else:
        reply = Mentat(paths[1] if len(paths) == 2 else ".").ask(request)
    print(json.dumps(reply, separators=(",", ":"), ensure_ascii=False))
    sys.exit(0 if reply["ok"] else 1)


def _cmd_diff(paths, flags) -> None:
    """The same comparison the Mentat answers as `changed-since`, asked
    through the Mentat so the two cannot drift."""
    import json
    import os.path

    from .mentat import Mentat

    before, after = Path(paths[0]).resolve(), Path(paths[1]).resolve()
    root = Path(os.path.commonpath([before.parent, after.parent]))
    reply = Mentat(root).ask(
        {
            "ask": "changed-since",
            "before": {"path": str(before.relative_to(root))},
            "after": {"path": str(after.relative_to(root))},
        }
    )
    if not reply["ok"]:
        print(f"error: {reply['error']['message']}", file=sys.stderr)
        sys.exit(2)
    if flags.get("--json"):
        print(json.dumps(reply, separators=(",", ":"), ensure_ascii=False))
    else:
        for change in reply["definitions"]:
            before_name = change["before"] or "<added>"
            after_name = change["after"] or "<removed>"
            print(f"{change['change']}: {before_name} -> {after_name}")
    sys.exit(1 if reply["definitions"] else 0)


def _cmd_eval(paths, _flags) -> None:
    sys.exit(_eval(paths[0]))


def _cmd_stdin(_paths, _flags) -> None:
    sys.exit(_eval(sys.stdin.read()))


def _cmd_doc(paths, flags) -> None:
    if flags.get("--json"):
        sys.exit(_doc_json(paths[0]))
    sys.exit(_doc_file(Path(paths[0])))


def _cmd_lint(_paths, flags) -> None:
    sys.exit(_lint_project(as_json=bool(flags.get("--json"))))


def _cmd_fmt(_paths, flags) -> None:
    sys.exit(_format_project(check_only=bool(flags.get("--check"))))


def _cmd_notebook(paths, _flags) -> None:
    from .notebook import serve_notebook

    _open_file(lambda: serve_notebook(paths[0]))


def _cmd_export(paths, flags) -> None:
    from .notebook import export_notebook

    _open_file(lambda: print(export_notebook(paths[0], flags.get("-o"))))


def _cmd_kernel(paths, _flags) -> None:
    from .kernel import serve_kernel

    _open_file(lambda: serve_kernel(paths[0]))


def _cmd_setup(_paths, _flags) -> None:
    from .setup import main as setup_main

    sys.exit(setup_main())


COMMANDS = {
    "repl": Command("", "start the interactive interpreter", _cmd_repl),
    "run": Command("<file.mt>", "run a monty program", _cmd_run, (1, 1)),
    "fmt": Command(
        "[--check]",
        "format all monty files, or list what would change",
        _cmd_fmt,
        flags=frozenset({"--check"}),
    ),
    "lint": Command(
        "[--json]",
        "check all monty files in the current project",
        _cmd_lint,
        flags=frozenset({"--json"}),
    ),
    "test": Command("[filter]", "run the test blocks in all monty files", _cmd_test, (0, 1)),
    "doc": Command(
        "[--json] <file.mt|package>",
        "print a file or package's public names and docs",
        _cmd_doc,
        (1, 1),
        frozenset({"--json"}),
    ),
    "-e": Command("'<code>'", "evaluate inline monty and print the trailing value", _cmd_eval, (1, 1)),
    "-": Command("", "run a program from stdin", _cmd_stdin),
    "session": Command("", "stateful eval, JSON lines over stdio", _cmd_session),
    "mcp": Command("", "serve eval and Mentat tools over MCP", _cmd_mcp),
    "lsp": Command("", "serve the language server over stdio", _cmd_lsp),
    "mentat": Command("[root]", "static analysis, JSON lines over stdio", _cmd_mentat, (0, 1)),
    "ask": Command("<json> [root]", "make one static Mentat query", _cmd_ask, (1, 2)),
    "diff": Command(
        "<before.mt> <after.mt> [--json]",
        "compare checked definitions",
        _cmd_diff,
        (2, 2),
        frozenset({"--json"}),
    ),
    "notebook": Command("<file>", "open a reactive, local monty notebook", _cmd_notebook, (1, 1)),
    "export": Command(
        "<file> [-o out.html]",
        "render a monty notebook to HTML",
        _cmd_export,
        (1, 1),
        options=frozenset({"-o"}),
    ),
    "kernel": Command(
        "<file>", "serve a notebook kernel over stdio for editors", _cmd_kernel, (1, 1)
    ),
    "setup": Command("", "install optional media dependencies", _cmd_setup),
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
    if not args:
        repl()
        return
    if args[0] in ("-h", "--help"):
        _print_help()
        return
    command = COMMANDS.get(args[0])
    if command is None:
        _run_path(args[0])
        return
    try:
        paths, flags = _parse(
            args[1:],
            positional=command.positional,
            flags=command.flags,
            options=command.options,
        )
    except _BadArguments:
        _refuse(f"usage: monty {args[0]} {command.syntax}".rstrip())
    command.handler(paths, flags)


if __name__ == "__main__":
    main()
