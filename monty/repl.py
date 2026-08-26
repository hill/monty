import os
import re
import sys
from pathlib import Path

from .display import render
from .errors import MontyError
from .interp import Interpreter
from .lexer import KEYWORDS

BANNER = "monty 0.1, a media-native probabilistic language. ctrl-d leaves, tab completes."

RESET = "\x1b[0m"
DIM = "\x1b[2m"
RED = "\x1b[31m"
PROMPT_COLOR = "\x1b[2m"
TOKEN_COLORS = {
    "string": "\x1b[32m",
    "comment": "\x1b[2m",
    "number": "\x1b[36m",
    "keyword": "\x1b[35m",
}

#: One pass over a line: strings first so a # inside one stays a string,
#: then comments, numbers and durations, then words.
_TOKENS = re.compile(
    r'(?P<string>f?"(?:\\.|[^"\\])*(?:"|$))'
    r"|(?P<comment>#.*$)"
    r"|(?P<number>(?:\b\d+(?:\.\d+)?|\.\d+)s?\b)"
    r"|(?P<word>[A-Za-z_][A-Za-z0-9_]*)"
)


def _color_on() -> bool:
    return (
        sys.stdout.isatty()
        and sys.stdin.isatty()
        and not os.environ.get("NO_COLOR")
        and os.environ.get("TERM") != "dumb"
    )


def highlight(line: str) -> str:
    """The line with colour on keywords, literals and comments."""

    def paint(match: re.Match) -> str:
        kind = match.lastgroup
        text = match.group(0)
        if kind == "word":
            if text not in KEYWORDS:
                return text
            kind = "keyword"
        return f"{TOKEN_COLORS[kind]}{text}{RESET}"

    return _TOKENS.sub(paint, line)


def completion_candidates(text: str, buffer: str, interpreter: Interpreter) -> list[str]:
    """Names that could complete `text` at the end of `buffer`."""
    from .check import BUILTINS, LIST_METHODS, MEDIA_METHODS, STR_METHODS, STREAM_METHODS

    head = buffer[: len(buffer) - len(text)] if text else buffer
    if head.endswith("."):
        owner_match = re.search(r"([A-Za-z_][A-Za-z0-9_]*)\.$", head)
        members: set[str] = set()
        owner = None
        if owner_match:
            owner = interpreter.globals.vars.get(owner_match.group(1))
        if isinstance(owner, dict):
            members = set(owner)
        elif owner is not None and isinstance(getattr(owner, "fields", None), dict):
            members = {name for name in owner.fields if not name.startswith("_")}
        elif isinstance(owner, str):
            members = set(STR_METHODS)
        elif isinstance(owner, list):
            members = set(LIST_METHODS)
        else:
            members = (
                {name for _, name in MEDIA_METHODS}
                | set(LIST_METHODS)
                | set(STR_METHODS)
                | set(STREAM_METHODS)
            )
        return sorted(name for name in members if name.startswith(text))
    names = set(KEYWORDS) | set(BUILTINS) | set(interpreter.globals.vars)
    return sorted(name for name in names if name.startswith(text) and not name.startswith("_"))


def _setup_readline(interpreter: Interpreter):
    try:
        import readline
    except ImportError:
        return None

    matches: list[str] = []

    def complete(text: str, state: int):
        nonlocal matches
        if state == 0:
            matches = completion_candidates(
                text, readline.get_line_buffer(), interpreter
            )
        return matches[state] if state < len(matches) else None

    readline.set_completer(complete)
    readline.set_completer_delims(" \t\n()[]{},:+-*/%<>=~@|&?.\"")
    backend = getattr(readline, "backend", None) or (
        "editline" if "libedit" in (readline.__doc__ or "") else "readline"
    )
    if backend == "editline":
        readline.parse_and_bind("bind ^I rl_complete")
    else:
        readline.parse_and_bind("tab: complete")

    history = Path("~/.monty/history").expanduser()
    try:
        history.parent.mkdir(parents=True, exist_ok=True)
        readline.read_history_file(history)
    except OSError:
        pass
    readline.set_history_length(1000)
    return history


def _save_history(history):
    if history is None:
        return
    try:
        import readline

        readline.write_history_file(history)
    except OSError:
        pass


def _repaint(prompt: str, line: str) -> None:
    """Rewrite the line just entered with syntax colour, in place."""
    import shutil

    width = shutil.get_terminal_size().columns
    if len(prompt) + len(line) >= width:
        return  # a wrapped line occupies several rows; leave it alone
    sys.stdout.write(f"\x1b[F\x1b[2K{PROMPT_COLOR}{prompt}{RESET}{highlight(line)}\n")
    sys.stdout.flush()


def repl():
    interp = Interpreter()
    history = _setup_readline(interp)
    colours = _color_on()
    print(BANNER)
    buffer = ""
    interrupted = False
    while True:
        prompt = "  ... " if buffer else "monty> "
        try:
            line = input(prompt)
        except EOFError:
            print()
            _save_history(history)
            return
        except KeyboardInterrupt:
            print()
            if buffer:
                buffer = ""
                interrupted = False
                continue
            if interrupted:
                _save_history(history)
                return
            interrupted = True
            print("(press ctrl-c again, or ctrl-d, to leave)")
            continue
        interrupted = False
        if colours:
            _repaint(prompt, line)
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
            message = e.render()
            if colours:
                message = re.sub(r"^error", f"{RED}error{RESET}", message)
                message = re.sub(r"^(  try:.*)$", f"{DIM}\\1{RESET}", message, flags=re.MULTILINE)
            print(message)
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
