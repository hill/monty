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
    print("  run <file.mt>  run a monty program")
    print("  fmt               format all monty files in the current project")
    print("  lint              check all monty files in the current project")
    print("  test [filter]     run the test blocks in all monty files")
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


def _format_project() -> int:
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

    for path, source, formatted in rendered:
        if source != formatted:
            path.write_text(formatted)
            print(path)
    return 0


def _run_tests(path: Path, pattern: str | None) -> tuple[list, list]:
    """Run one file's test blocks. Returns (passed names, failures), where a
    failure is (display name, message, captured output)."""
    import hashlib
    from contextlib import redirect_stdout
    from io import StringIO

    from . import ast as A
    from . import dist as D
    from .interp import Env, Interpreter
    from .values import pretty

    source = path.read_text()
    # Look before running: a file with no tests must not be executed at all,
    # or `monty test` would run every program in the tree as a side effect.
    if not any(isinstance(stmt, A.TestDef) for stmt in parse(source)):
        return [], []

    interpreter = Interpreter(path=path)
    interpreter.collect_tests = []
    with redirect_stdout(StringIO()):
        interpreter.run(source)

    passed, failures = [], []
    for node in interpreter.collect_tests:
        cases = [(node.name, None)]
        if node.cases is not None:
            values = interpreter.eval(node.cases, interpreter.globals)
            cases = [(f"{node.name} {pretty(value)}", value) for value in values]
        for display, value in cases:
            if pattern and pattern not in f"{path}::{display}":
                continue
            # A stable per-test seed, derived from the name rather than the
            # file's contents, so a test's samples survive unrelated edits.
            digest = hashlib.sha256(f"{path}\0{display}".encode()).hexdigest()
            D.set_seed(int(digest[:16], 16))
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
                        # Teardown runs even when the body failed, so a
                        # handle a before block opened is still released.
                        for hook in afters:
                            interpreter.exec_block(hook, env)
            except MontyError as error:
                failures.append((display, error.render(), output.getvalue()))
            except Exception as error:  # noqa: BLE001 - a test is a boundary
                failures.append((display, f"error: {error}", output.getvalue()))
            else:
                passed.append(display)
    return passed, failures


def _test_project(pattern: str | None = None) -> int:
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


def _lint_project() -> int:
    failed = False
    for path in _project_files():
        try:
            source = path.read_text()
            document = parse_notebook(source)
            for message in notebook_errors(document):
                print(f"{path}: error: {message}", file=sys.stderr)
                failed = True
            result = Checker(path=path).check_program(parse(source))
        except (MontyError, OSError) as error:
            message = error.render() if isinstance(error, MontyError) else str(error)
            print(f"{path}: {message}", file=sys.stderr)
            failed = True
            continue
        for diagnostic in result.diags:
            print(
                f"{path}:{diagnostic.line}:{diagnostic.col}: error: {diagnostic.message}",
                file=sys.stderr,
            )
            if diagnostic.hint:
                print(f"  try: {diagnostic.hint}", file=sys.stderr)
            failed = True
    return int(failed)


def main(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    if not args or args == ["repl"]:
        repl()
        return
    if args[0] in ("-h", "--help"):
        _print_help()
        return
    if args[0] == "repl":
        print("error: `monty repl` takes no arguments", file=sys.stderr)
        sys.exit(2)
    if args[0] == "test":
        if len(args) > 2:
            print("error: usage: monty test [filter]", file=sys.stderr)
            sys.exit(2)
        sys.exit(_test_project(args[1] if len(args) == 2 else None))
    if args[0] == "run":
        if len(args) != 2:
            print("error: usage: monty run <file.mt>", file=sys.stderr)
            sys.exit(2)
        path = args[1]
    else:
        path = args[0]
    if args[0] in ("fmt", "lint"):
        if len(args) != 1:
            print(f"error: `monty {args[0]}` takes no arguments", file=sys.stderr)
            sys.exit(2)
        command = _format_project if args[0] == "fmt" else _lint_project
        sys.exit(command())
    if args[0] in ("notebook", "export", "kernel"):
        if len(args) != 2:
            print(f"error: usage: monty {args[0]} <file.mt>", file=sys.stderr)
            sys.exit(2)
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
        return
    if args[0] == "setup":
        if len(args) != 1:
            print("error: `monty setup` takes no arguments", file=sys.stderr)
            sys.exit(2)
        from .setup import main as setup_main

        sys.exit(setup_main())
    try:
        run_file(path)
    except MontyError as e:
        print(e.render(), file=sys.stderr)
        sys.exit(1)
    except FileNotFoundError:
        print(f"error: no such file {path!r}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
