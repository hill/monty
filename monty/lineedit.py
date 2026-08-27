"""A raw-mode multi-line editor, so the REPL can colour an entry while it is
being typed. Python's readline module never exposes GNU readline's
rl_redisplay_function, and macOS ships libedit behind that module, so nothing
built on input() can paint a line before Enter.

Three parts, each usable on its own: Decoder turns bytes into key names, Editor
turns key names into buffer state, and Editor.render turns buffer state into an
escape string. Only read_entry touches a terminal.
"""

import os
import re
import shutil
import sys

DELIMS = " \t\n()[]{},:+-*/%<>=~@|&?.\""
OPENERS = "([{"
CLOSERS = ")]}"

# A complete CSI or SS3 sequence. Anything shorter that still starts with ESC
# is a sequence the terminal has not finished sending.
_ESCAPE = re.compile(rb"\x1b(?:\[[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]|O[\x40-\x7e])")

_CONTROL = {
    0x01: "home",
    0x02: "left",
    0x03: "interrupt",
    0x04: "eof",
    0x05: "end",
    0x06: "right",
    0x08: "backspace",
    0x09: "tab",
    0x0A: "newline",
    0x0B: "kill-line",
    0x0C: "clear",
    0x0D: "enter",
    0x0E: "down",
    0x10: "up",
    0x15: "kill-start",
    0x17: "kill-word",
    0x7F: "backspace",
}

_ESCAPES = {
    b"\x1b[A": "up",
    b"\x1b[B": "down",
    b"\x1b[C": "right",
    b"\x1b[D": "left",
    b"\x1bOA": "up",
    b"\x1bOB": "down",
    b"\x1bOC": "right",
    b"\x1bOD": "left",
    b"\x1b[H": "home",
    b"\x1b[F": "end",
    b"\x1bOH": "home",
    b"\x1bOF": "end",
    b"\x1b[1~": "home",
    b"\x1b[7~": "home",
    b"\x1b[4~": "end",
    b"\x1b[8~": "end",
    b"\x1b[3~": "delete",
    b"\x1b[Z": "backtab",
    b"\x1b[1;3D": "word-left",
    b"\x1b[1;3C": "word-right",
    b"\x1b[1;5D": "word-left",
    b"\x1b[1;5C": "word-right",
    # Shift+Enter and Ctrl+Enter only reach a program under the kitty keyboard
    # protocol or xterm's modifyOtherKeys. Terminal.app sends nothing for
    # either, which is why alt+enter and ctrl-j carry the same meaning.
    b"\x1b[13;2u": "newline",
    b"\x1b[13;5u": "newline",
    b"\x1b[27;2;13~": "newline",
    b"\x1b[27;5;13~": "newline",
}

_ALT = {
    b"\r": "newline",
    b"\n": "newline",
    b"\x7f": "kill-word",
    b"b": "word-left",
    b"f": "word-right",
}


class Decoder:
    """Bytes to (name, text) keys. Holds back a partial escape sequence or a
    split UTF-8 character until the rest of it arrives, and queues whole keys
    so a paste survives the entry it was pasted into."""

    def __init__(self):
        self.buf = b""
        self.keys: list[tuple[str, str]] = []

    def feed(self, data: bytes) -> None:
        self.buf += data
        while self.buf:
            key, taken = self._one()
            if taken == 0:
                break
            self.buf = self.buf[taken:]
            if key is not None:
                self.keys.append(key)

    def next(self) -> tuple[str, str] | None:
        return self.keys.pop(0) if self.keys else None

    def _one(self):
        b = self.buf
        if b[0] == 0x1B:
            if len(b) == 1:
                return None, 0
            if b[1] in b"[O":
                match = _ESCAPE.match(b)
                if not match:
                    return None, 0
                name = _ESCAPES.get(match.group(0))
                return (name, "") if name else None, match.end()
            for suffix, name in _ALT.items():
                if b[1:].startswith(suffix):
                    return (name, ""), 1 + len(suffix)
            return None, 2  # an alt-key nothing is bound to
        if b[0] < 0x20 or b[0] == 0x7F:
            name = _CONTROL.get(b[0])
            return (name, "") if name else None, 1
        width = _utf8_width(b[0])
        if len(b) < width:
            return None, 0
        try:
            return ("char", b[:width].decode()), width
        except UnicodeDecodeError:
            return None, 1


def _utf8_width(first: int) -> int:
    if first < 0x80:
        return 1
    if first >= 0xF0:
        return 4
    if first >= 0xE0:
        return 3
    return 2


class Editor:
    """The buffer and the cursor. Nothing here reads or writes a terminal, so
    every editing rule is a plain unit test."""

    def __init__(self, *, accept=None, complete=None, spans=None, history=None, indent=2):
        #: Whether Enter submits. False means the entry is unfinished, and
        #: Enter opens a new line instead.
        self.accept = accept or (lambda text: True)
        self.complete = complete or (lambda word, prefix: [])
        self.spans = spans or (lambda line: [])
        self.indent = indent
        self.history = list(history or [])
        self.lines = [""]
        self.row = 0
        self.col = 0
        self.hindex = None
        self.draft = ""
        self.interrupted = False
        #: Candidates an ambiguous tab could not narrow, for the caller to
        #: print. Cleared on the next key.
        self.listing = None

    @property
    def text(self) -> str:
        return "\n".join(self.lines)

    def load(self, text: str) -> None:
        self.lines = text.split("\n")
        self.row = len(self.lines) - 1
        self.col = len(self.lines[self.row])

    def reset(self) -> None:
        self.lines = [""]
        self.row = self.col = 0
        self.hindex = None
        self.draft = ""
        self.listing = None

    # editing

    def key(self, name: str, text: str = ""):  # noqa: C901 - one arm per key the editor binds
        """Apply one key. Returns None, or submit, eof or interrupt."""
        self.listing = None
        line = self.lines[self.row]
        match name:
            case "char":
                self._insert(text)
            case "enter":
                if self.accept(self.text):
                    return "submit"
                self._newline()
            case "newline":
                self._newline()
            case "tab":
                self._tab()
            case "backtab":
                self._dedent()
            case "backspace":
                self._backspace(line)
            case "delete":
                self._delete(line)
            case "eof":
                if not self.text:
                    return "eof"
                self._delete(line)
            case "interrupt":
                return "interrupt"
            case "left":
                self._move(-1, line)
            case "right":
                self._move(1, line)
            case "word-left":
                self.col = _word_start(line, self.col)
            case "word-right":
                self.col = _word_end(line, self.col)
            case "home":
                self.col = 0
            case "end":
                self.col = len(line)
            case "kill-line":
                self.lines[self.row] = line[: self.col]
            case "kill-start":
                self.lines[self.row] = line[self.col :]
                self.col = 0
            case "kill-word":
                start = _word_start(line, self.col)
                self.lines[self.row] = line[:start] + line[self.col :]
                self.col = start
            case "up":
                self._walk(-1)
            case "down":
                self._walk(1)
        return None

    def _backspace(self, line: str) -> None:
        if self.col:
            # Backspace over indentation removes a whole level, so a tab and a
            # backspace undo each other.
            back = self._step() if not line[: self.col].strip() else 1
            self.lines[self.row] = line[: self.col - back] + line[self.col :]
            self.col -= back
        elif self.row:
            above = self.lines[self.row - 1]
            self.lines[self.row - 1] = above + line
            del self.lines[self.row]
            self.row -= 1
            self.col = len(above)

    def _delete(self, line: str) -> None:
        if self.col < len(line):
            self.lines[self.row] = line[: self.col] + line[self.col + 1 :]
        elif self.row < len(self.lines) - 1:
            self.lines[self.row] = line + self.lines[self.row + 1]
            del self.lines[self.row + 1]

    def _move(self, step: int, line: str) -> None:
        """One character left or right. The ends of a line lead into the line
        beside it, so a block reads as one run of characters."""
        if 0 <= self.col + step <= len(line):
            self.col += step
        elif step < 0 and self.row:
            self.row -= 1
            self.col = len(self.lines[self.row])
        elif step > 0 and self.row < len(self.lines) - 1:
            self.row += 1
            self.col = 0

    def _walk(self, step: int) -> None:
        """One line up or down. History is only reached from the edges of the
        entry, so a block can be edited without losing it."""
        row = self.row + step
        if 0 <= row < len(self.lines):
            self.row = row
            self.col = min(self.col, len(self.lines[row]))
        else:
            self._recall(step)

    def _insert(self, text: str) -> None:
        line = self.lines[self.row]
        if text in CLOSERS and self.col and not line[: self.col].strip():
            self._dedent()
            line = self.lines[self.row]
        self.lines[self.row] = line[: self.col] + text + line[self.col :]
        self.col += len(text)

    def _newline(self) -> None:
        line = self.lines[self.row]
        head, tail = line[: self.col], line[self.col :]
        lead = head[: len(head) - len(head.lstrip())]
        body = head.rstrip()
        if body and body[-1] in OPENERS:
            lead += " " * self.indent
        self.lines[self.row] = head
        self.lines.insert(self.row + 1, lead + tail)
        self.row += 1
        self.col = len(lead)

    def _step(self) -> int:
        """One indent level from the current column, so indenting always lands
        on a multiple of the indent whatever column it starts from."""
        return self.col % self.indent or self.indent

    def _dedent(self) -> None:
        line = self.lines[self.row]
        lead = len(line) - len(line.lstrip())
        if not lead:
            return
        back = lead % self.indent or self.indent
        self.lines[self.row] = line[back:]
        self.col = max(0, self.col - back)

    def _tab(self) -> None:
        line = self.lines[self.row]
        prefix = line[: self.col]
        if not prefix.strip():
            self._insert(" " * (self.indent - self.col % self.indent))
            return
        word = _word(prefix)
        candidates = self.complete(word, prefix)
        if not candidates:
            return
        shared = candidates[0] if len(candidates) == 1 else os.path.commonprefix(candidates)
        if len(shared) > len(word):
            start = self.col - len(word)
            self.lines[self.row] = line[:start] + shared + line[self.col :]
            self.col = start + len(shared)
        elif len(candidates) > 1:
            self.listing = candidates

    def _recall(self, step: int) -> None:
        if self.hindex is None:
            if step > 0 or not self.history:
                return
            self.draft = self.text
            self.hindex = len(self.history)
        index = self.hindex + step
        if index < 0:
            return
        self.hindex = min(index, len(self.history))
        past = self.hindex < len(self.history)
        self.load(self.history[self.hindex] if past else self.draft)
        if not past:
            self.hindex = None

    # rendering

    def wrap(self, width: int, margin: int = 1) -> list[tuple[int, int, int]]:
        """Display rows as (line, start, end). The editor wraps rather than the
        terminal, so no row reaches the autowrap column and the row count stays
        exact."""
        inner = max(1, width - margin - 1)
        rows = []
        for i, line in enumerate(self.lines):
            start = 0
            while True:
                end = min(len(line), start + inner)
                rows.append((i, start, end))
                if end >= len(line):
                    break
                start = end
        return rows

    def cursor(self, rows: list[tuple[int, int, int]], margin: int = 1) -> tuple[int, int]:
        found = (len(rows) - 1, margin)
        for n, (i, start, end) in enumerate(rows):
            if i == self.row and start <= self.col <= end:
                found = (n, margin + self.col - start)
        return found

    def render(self, width: int, above: int = 0, margin: int = 1) -> tuple[str, int]:
        """The escape string that redraws the entry, and the row the cursor
        ends on. `above` is how far the cursor sits below the top of the
        previous drawing."""
        rows = self.wrap(width, margin)
        crow, ccol = self.cursor(rows, margin)
        out = [f"\x1b[{above}A" if above else "", "\r\x1b[J"]
        for n, (i, start, end) in enumerate(rows):
            out.append("\r\n" if n else "")
            out.append(" " * margin)
            out.append(self._paint(self.lines[i], start, end))
        back = len(rows) - 1 - crow
        out.append(f"\x1b[{back}A" if back else "")
        out.append("\r")
        out.append(f"\x1b[{ccol}C" if ccol else "")
        return "".join(out), crow

    def _paint(self, line: str, start: int, end: int) -> str:
        out = []
        at = start
        for span_start, span_end, colour in self.spans(line):
            if span_end <= start or span_start >= end:
                continue
            lo, hi = max(span_start, start), min(span_end, end)
            out.append(line[at:lo])
            out.append(f"{colour}{line[lo:hi]}\x1b[0m")
            at = hi
        out.append(line[at:end])
        return "".join(out)


def _word(prefix: str) -> str:
    i = len(prefix)
    while i and prefix[i - 1] not in DELIMS:
        i -= 1
    return prefix[i:]


def _word_start(line: str, col: int) -> int:
    i = col
    while i and line[i - 1].isspace():
        i -= 1
    while i and not line[i - 1].isspace():
        i -= 1
    return i


def _word_end(line: str, col: int) -> int:
    i = col
    while i < len(line) and line[i].isspace():
        i += 1
    while i < len(line) and not line[i].isspace():
        i += 1
    return i


def usable(stream=None) -> bool:
    """Whether the raw-mode editor can run. A pipe, a dumb terminal or a
    platform without termios falls back to input()."""
    stream = stream or sys.stdin
    try:
        import termios  # noqa: F401
    except ImportError:
        return False
    return (
        stream.isatty()
        and sys.stdout.isatty()
        and not os.environ.get("NO_COLOR")
        and os.environ.get("TERM") != "dumb"
    )


def read_entry(editor: Editor, decoder: Decoder, header: str = "") -> str | None:
    """Edit one entry in raw mode. Returns the text, or None for both ctrl-d
    and ctrl-c. editor.interrupted tells the two apart."""
    import termios
    import tty

    fd = sys.stdin.fileno()
    out = sys.stdout
    editor.interrupted = False
    saved = termios.tcgetattr(fd)
    try:
        tty.setraw(fd)
        frame, above = editor.render(_width())
        out.write(frame)
        out.flush()
        while True:
            key = decoder.next()
            if key is None:
                data = os.read(fd, 4096)
                if not data:
                    return None
                decoder.feed(data)
                continue
            if key[0] == "clear":
                out.write("\x1b[2J\x1b[H" + header.replace("\n", "\r\n"))
                above = 0
            action = editor.key(*key)
            if action:
                # A paste holds the redraw back, so the last frame can still be
                # owed here. Draw it, or the entry never appears above its result.
                frame, above = editor.render(_width(), above)
                out.write(frame)
                _park(out, editor, above)
                editor.interrupted = action == "interrupt"
                return editor.text if action == "submit" else None
            if editor.listing is not None:
                _park(out, editor, above)
                out.write(_columns(editor.listing, _width()).replace("\n", "\r\n"))
                above = 0
            if decoder.keys:
                continue  # a paste redraws once, at the end
            frame, above = editor.render(_width(), above)
            out.write(frame)
            out.flush()
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, saved)


def _park(out, editor: Editor, above: int) -> None:
    """Move the cursor from wherever it sits to a fresh line below the entry."""
    rows = editor.wrap(_width())
    crow, _ = editor.cursor(rows)
    below = len(rows) - 1 - crow
    out.write(f"\x1b[{below}B" if below else "")
    out.write("\r\n")
    out.flush()


def _columns(names: list[str], width: int) -> str:
    step = max(len(name) for name in names) + 2
    per = max(1, (width - 1) // step)
    rows = [
        "".join(name.ljust(step) for name in names[i : i + per]).rstrip()
        for i in range(0, len(names), per)
    ]
    return "\n".join(rows) + "\n"


def _width() -> int:
    return shutil.get_terminal_size((80, 24)).columns
