from .display import render
from .errors import MontyError
from .interp import Interpreter

BANNER = "monty 0.1, a media-native probabilistic language. ctrl-d to leave."


def repl():
    try:
        import readline  # noqa: F401
    except ImportError:
        pass
    print(BANNER)
    interp = Interpreter()
    buffer = ""
    while True:
        prompt = "  ... " if buffer else "monty> "
        try:
            line = input(prompt)
        except EOFError:
            print()
            return
        except KeyboardInterrupt:
            print()
            buffer = ""
            continue
        buffer = buffer + "\n" + line if buffer else line
        if _unclosed(buffer):
            continue
        src, buffer = buffer, ""
        if not src.strip():
            continue
        try:
            result = interp.run(src, autouse=True)
            if result is not None:
                print(render(result).text)
        except MontyError as e:
            print(e.render())
        except KeyboardInterrupt:
            # The entry dies; the session and its bindings live on.
            print("interrupted")


def _unclosed(src: str) -> bool:
    depth = 0
    in_str = False
    i = 0
    while i < len(src):
        c = src[i]
        if in_str:
            if c == "\\":
                i += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif c == "#":
            while i < len(src) and src[i] != "\n":
                i += 1
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        i += 1
    return depth > 0 or in_str
