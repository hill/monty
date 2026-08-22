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
    print("  run <file.monty>  run a monty program")
    print("  fmt               format all monty files in the current project")
    print("  lint              check all monty files in the current project")
    print("  notebook <file>   open a reactive, local monty notebook")
    print("  export <file>     render a monty notebook to HTML")
    print("  kernel <file>     serve a notebook kernel over stdio for editors")
    print("  setup             install optional media dependencies")
    print()
    print("For compatibility, `monty` starts the REPL and `monty <file.monty>` runs a file.")


def _project_files() -> list[Path]:
    ignored = {"build", "dist", "node_modules", "__pycache__"}
    return sorted(
        path
        for path in Path(".").rglob("*.monty")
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


def _lint_project() -> int:
    failed = False
    for path in _project_files():
        try:
            source = path.read_text()
            document = parse_notebook(source)
            for message in notebook_errors(document):
                print(f"{path}: error: {message}", file=sys.stderr)
                failed = True
            result = Checker().check_program(parse(source))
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
    if args[0] == "run":
        if len(args) != 2:
            print("error: usage: monty run <file.monty>", file=sys.stderr)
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
            print(f"error: usage: monty {args[0]} <file.monty>", file=sys.stderr)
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
