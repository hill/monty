import os
import re
import shutil
import sys
from pathlib import Path

from . import lineedit
from .check import (
    BUILTINS,
    LIST_METHODS,
    MAP_METHODS,
    MEDIA_METHODS,
    SET_METHODS,
    STR_METHODS,
    STREAM_METHODS,
)
from .display import render
from .errors import MontyError
from .interp import Interpreter
from .lexer import KEYWORDS
from .values import Builtin, Closure, MontyMap, MontySet

VERSION = "0.1"
HISTORY = Path("~/.monty/history").expanduser()

RESET = "\x1b[0m"
DIM = "\x1b[2m"
RED = "\x1b[31m"
TOKEN_COLORS = {
    "string": "\x1b[32m",
    "comment": "\x1b[2m",
    "number": "\x1b[36m",
    "keyword": "\x1b[35m",
    "interpolation": "\x1b[33m",
}

#: A ${...} inside a string span. One brace deep is enough for a
#: highlighter; the lexer owns the real nesting rules.
_INTERPOLATION = re.compile(r"(?<!\\)\$\{[^}]*\}?")

#: A normal curve, drawn dim at the tails and bright at the mean.
CURVE = "▁▂▃▅▇█▇▅▃▂▁"
RAMP = (238, 241, 244, 247, 250, 253, 250, 247, 244, 241, 238)

#: One pass over a line: strings first so a # inside one stays a string,
#: then comments, numbers and durations, then words.
_TOKENS = re.compile(
    r'(?P<string>"(?:\\.|[^"\\])*(?:"|$))'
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


def spans(line: str) -> list[tuple[int, int, str]]:
    """Coloured runs over the plain text, as (start, end, escape). The editor
    needs offsets rather than a painted string, because a soft wrap can fall
    inside a token and escape codes would throw off the width count."""
    found = []
    for match in _TOKENS.finditer(line):
        kind = match.lastgroup
        if kind == "word":
            if match.group(0) not in KEYWORDS:
                continue
            kind = "keyword"
        if kind == "string":
            at = match.start()
            for inner in _INTERPOLATION.finditer(match.group(0)):
                if match.start() + inner.start() > at:
                    found.append((at, match.start() + inner.start(), TOKEN_COLORS["string"]))
                found.append((
                    match.start() + inner.start(),
                    match.start() + inner.end(),
                    TOKEN_COLORS["interpolation"],
                ))
                at = match.start() + inner.end()
            found.append((at, match.end(), TOKEN_COLORS["string"]))
            continue
        found.append((match.start(), match.end(), TOKEN_COLORS[kind]))
    return found


def highlight(line: str) -> str:
    """The line with colour on keywords, literals and comments."""
    out = []
    at = 0
    for start, end, colour in spans(line):
        out.append(line[at:start])
        out.append(f"{colour}{line[start:end]}{RESET}")
        at = end
    out.append(line[at:])
    return "".join(out)


def banner(colour: bool) -> str:
    if not colour:
        return f"{CURVE}  monty {VERSION}"
    bars = "".join(f"\x1b[38;5;{shade}m{bar}" for shade, bar in zip(RAMP, CURVE))
    return f"{bars}{RESET}{DIM}  monty {VERSION}{RESET}"


def rule(colour: bool) -> str:
    line = "monty " + "─" * max(1, shutil.get_terminal_size((80, 24)).columns - 7)
    return f"{DIM}{line}{RESET}" if colour else line


def completion_candidates(text: str, buffer: str, interpreter: Interpreter) -> list[str]:
    """Names that could complete `text` at the end of `buffer`."""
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
        elif isinstance(owner, MontyMap):
            members = set(MAP_METHODS)
        elif isinstance(owner, MontySet):
            members = set(SET_METHODS)
        else:
            members = (
                {name for _, name in MEDIA_METHODS}
                | set(LIST_METHODS)
                | set(STR_METHODS)
                | set(STREAM_METHODS)
                | set(MAP_METHODS)
                | set(SET_METHODS)
            )
        # A dot falls back to a function in scope, so every callable is a
        # candidate after one, whatever the owner turned out to be.
        members |= {
            name for name, value in interpreter.globals.vars.items()
            if isinstance(value, (Closure, Builtin)) and not name.startswith("_")
        }
        return sorted(name for name in members if name.startswith(text))
    names = set(KEYWORDS) | set(BUILTINS) | set(interpreter.globals.vars)
    return sorted(name for name in names if name.startswith(text) and not name.startswith("_"))


def load_history() -> list[str]:
    """Entries oldest first. A newline inside an entry is stored escaped, so a
    whole block comes back as one entry."""
    try:
        raw = HISTORY.read_text().splitlines()
    except OSError:
        return []
    return [_unescape(line) for line in raw if line and not line.startswith("_HiStOrY_")]


def save_history(entries: list[str]) -> None:
    try:
        HISTORY.parent.mkdir(parents=True, exist_ok=True)
        HISTORY.write_text("".join(f"{_escape(e)}\n" for e in entries[-1000:]))
    except OSError:
        pass


def _escape(entry: str) -> str:
    return entry.replace("\\", "\\\\").replace("\n", "\\n")


def _unescape(line: str) -> str:
    out = []
    i = 0
    while i < len(line):
        if line[i] == "\\" and i + 1 < len(line):
            out.append("\n" if line[i + 1] == "n" else line[i + 1])
            i += 2
        else:
            out.append(line[i])
            i += 1
    return "".join(out)


def repl():
    interp = Interpreter()
    colours = _color_on()
    print(banner(colours))
    if lineedit.usable():
        _live(interp)
    else:
        _plain(interp, colours)


def _live(interp: Interpreter):
    """The raw-mode editor. Every entry opens with a rule and sits one space
    in, so a result at column 0 reads differently from what was typed."""
    entries = load_history()
    editor = lineedit.Editor(
        accept=lambda text: not _unclosed(text),
        complete=lambda word, prefix: completion_candidates(word, prefix, interp),
        spans=spans,
    )
    editor.history = entries  # one list, so an accepted entry is recallable at once
    decoder = lineedit.Decoder()
    armed = False
    while True:
        header = "\n" + rule(True) + "\n"
        sys.stdout.write(header)
        editor.reset()
        src = lineedit.read_entry(editor, decoder, header)
        if src is None:
            if not editor.interrupted:
                save_history(entries)
                return
            if editor.text.strip():
                armed = False
                continue
            if armed:
                save_history(entries)
                return
            armed = True
            print(f"{DIM}ctrl-c again to leave{RESET}")
            continue
        armed = False
        if not src.strip():
            continue
        if not entries or entries[-1] != src:
            entries.append(src)
        _evaluate(interp, src, True)


def _plain(interp: Interpreter, colours: bool):
    """A pipe, a dumb terminal or a platform without termios. No colour, and
    an unfinished entry falls back to a continuation prompt."""
    buffer = ""
    armed = False
    while True:
        prompt = "  ... " if buffer else "monty> "
        try:
            line = input(prompt)
        except EOFError:
            print()
            return
        except KeyboardInterrupt:
            print()
            if buffer:
                buffer = ""
                armed = False
                continue
            if armed:
                return
            armed = True
            print("(press ctrl-c again, or ctrl-d, to leave)")
            continue
        armed = False
        buffer = buffer + "\n" + line if buffer else line
        if _unclosed(buffer):
            continue
        src, buffer = buffer, ""
        if src.strip():
            _evaluate(interp, src, colours)


def _evaluate(interp: Interpreter, src: str, colours: bool) -> None:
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
