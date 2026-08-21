import sys

from .errors import MontyError
from .interp import run_file
from .repl import repl


def _print_help():
    print("usage: monty <command> [args]")
    print()
    print("commands:")
    print("  repl              start the interactive interpreter")
    print("  run <file.monty>  run a monty program")
    print("  setup             install optional media dependencies")
    print()
    print("For compatibility, `monty` starts the REPL and `monty <file.monty>` runs a file.")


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
