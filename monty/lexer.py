from dataclasses import dataclass

from .errors import MontyError

SIMPLE_ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", '"': '"', "\\": "\\", "$": "$"}


def read_escape(src: str, j: int, line: int) -> tuple[str, int]:
    """One backslash escape, starting at the backslash. Returns the text it
    stands for and the index after it. An escape nobody knows is an error,
    not a dropped backslash: silently losing one is how \\u65e5 becomes
    the letter u."""
    if j + 1 >= len(src):
        raise MontyError("a string ends with a backslash", line)
    kind = src[j + 1]
    if kind in SIMPLE_ESCAPES:
        return SIMPLE_ESCAPES[kind], j + 2
    if kind in ("u", "x"):
        width = 4 if kind == "u" else 2
        digits = src[j + 2 : j + 2 + width]
        if len(digits) < width or any(d not in "0123456789abcdefABCDEF" for d in digits):
            raise MontyError(
                f"\\{kind} wants {width} hex digits", line,
                hint="\\u65e5 is one character, \\x41 is another",
            )
        return chr(int(digits, 16)), j + 2 + width
    raise MontyError(
        f"unknown escape \\{kind}", line,
        hint="a backslash that means itself is written \\\\",
    )

# `to`, `near`, `within` and `where` are missing here on purpose. Each one
# only ever follows a complete expression or type, so a name in that
# position cannot be anything else and the parser recognises them by
# spelling. Reserving them cost three renames in a fortnight of use.
KEYWORDS = {
    "let", "fn", "if", "else", "for", "while", "in", "return", "break", "continue",
    "true", "false", "missing", "and", "or", "not",
    "type", "as", "yield", "test", "assert", "use", "native", "foreign",
    "match",
}

TWO_CHAR = {"==", "!=", "<=", ">=", "->", "??", "=>", "<<", ">>", "|>"}
ONE_CHAR = set("+-*/%<>=~@|(){}[],:.?&^")


@dataclass
class Token:
    kind: str  # NUM DUR STR FSTR NAME KW OP DOC EOF
    value: object
    line: int
    col: int = 0


def _flush(parts: list, text: list):
    """Close off the run of plain text a template string has gathered."""
    if text:
        parts.append(("text", "".join(text)))
        text.clear()


class _Scanner:
    """The position, the line and the tokens so far.

    Every read_ method starts at self.i, appends what it read, and leaves
    self.i on the first character it did not consume. A token that spans
    lines carries the line it opened on, so its error points at the quote
    and not at wherever the source ran out.
    """

    def __init__(self, src: str):
        self.src = src
        self.n = len(src)
        self.i = 0
        self.line = 1
        self.line_start = 0
        self.toks: list[Token] = []
        # Remarks reach no later stage, so only the formatter, which has to
        # put them back where they were, ever reads these.
        self.comments: list[tuple[int, str]] = []

    def col(self, at: int) -> int:
        return at - self.line_start + 1

    def peek(self, ahead: int = 1) -> str:
        at = self.i + ahead
        return self.src[at] if at < self.n else ""

    def emit(self, kind: str, value, at: int):
        self.toks.append(Token(kind, value, self.line, self.col(at)))

    def newline(self, at: int):
        self.line += 1
        self.line_start = at + 1

    def step(self):
        c = self.src[self.i]
        if c == "\n":
            self.newline(self.i)
            self.i += 1
        elif c in " \t\r":
            self.i += 1
        elif c == "#":
            self.read_comment()
        elif c.isdigit() or (c == "." and self.peek().isdigit()):
            self.read_number()
        elif c == "f" and self.peek() == '"':
            raise MontyError(
                "the f prefix is gone, every string interpolates",
                self.line,
                hint='"hi ${name}"',
            )
        elif c == '"':
            self.read_string()
        elif c.isalpha() or c == "_":
            self.read_word()
        else:
            self.read_operator()

    def read_comment(self):
        # A line-leading ## is a doc comment and reaches the parser.
        start = self.i
        is_doc = self.src[start : start + 2] == "##" and not self.src[self.line_start : start].strip()
        while self.i < self.n and self.src[self.i] != "\n":
            self.i += 1
        if is_doc:
            text = self.src[start + 2 : self.i].removeprefix(" ")
            self.emit("DOC", text.rstrip(), start)
        else:
            self.comments.append((self.line, self.src[start : self.i].rstrip()))

    def read_number(self):
        start = self.i
        j = start
        while j < self.n and (self.src[j].isdigit() or self.src[j] == "."):
            j += 1
        text = self.src[start:j]
        if text.count(".") > 1:
            raise MontyError(f"bad number {text!r}", self.line)
        value = float(text)
        # A trailing s makes a duration literal, as in 3.5s, but only where
        # no name character follows: 3seconds is 3 and then seconds.
        after = self.src[j + 1] if j + 1 < self.n else ""
        if j < self.n and self.src[j] == "s" and not (after.isalnum() or after == "_"):
            self.emit("DUR", value, start)
            j += 1
        else:
            self.emit("NUM", value, start)
        self.i = j

    def read_word(self):
        start = self.i
        j = start
        while j < self.n and (self.src[j].isalnum() or self.src[j] == "_"):
            j += 1
        word = self.src[start:j]
        self.emit("KW" if word in KEYWORDS else "NAME", word, start)
        self.i = j

    def read_operator(self):
        for width, table in ((3, ("...",)), (2, TWO_CHAR), (1, ONE_CHAR)):
            op = self.src[self.i : self.i + width]
            if op in table:
                self.emit("OP", op, self.i)
                self.i += width
                return
        raise MontyError(f"unexpected character {self.src[self.i]!r}", self.line)

    def read_string(self):
        """A string literal. Every string is a template: ${expr} opens an
        interpolation, a bare $ is just a dollar, and \\$ writes a literal
        dollar that never opens one. With no ${ the token is a plain STR,
        which is what the positions that demand a literal key off."""
        start = self.i
        start_line, start_col = self.line, self.col(start)
        parts: list = []
        text: list[str] = []
        j = start + 1
        while True:
            if j >= self.n:
                raise MontyError("unterminated string", start_line)
            ch = self.src[j]
            if ch == "\\":
                piece, j = read_escape(self.src, j, self.line)
                text.append(piece)
            elif ch == "$" and self.src[j + 1 : j + 2] == "{":
                _flush(parts, text)
                part, j = self.read_interpolation(j + 1)
                parts.append(part)
            elif ch == '"':
                j += 1
                break
            else:
                if ch == "\n":
                    self.newline(j)
                text.append(ch)
                j += 1
        if not parts:
            self.toks.append(Token("STR", "".join(text), start_line, start_col))
            self.i = j
            return
        _flush(parts, text)
        self.toks.append(Token("FSTR", parts, start_line, start_col))
        self.i = j

    def read_interpolation(self, at: int):
        """The expression between a { at `at` and the } that closes it."""
        expr_line, expr_col = self.line, self.col(at + 1)
        k = self.find_close(at + 1, expr_line)
        source = self.src[at + 1 : k - 1]
        if not source.strip():
            raise MontyError("empty ${} interpolation", expr_line)
        return ("expr", source, expr_line, expr_col), k

    def find_close(self, k: int, opened: int) -> int:
        """The index after the } closing an interpolation. Braces nest, so
        this counts depth rather than stopping at the first one."""
        depth = 1
        while k < self.n and depth:
            e = self.src[k]
            if e == '"':
                k = self.skip_string(k + 1)
                continue
            if e == "\\":
                k += 1  # a stray escape, reported by the sub-lexer
            elif e == "{":
                depth += 1
            elif e == "}":
                depth -= 1
            elif e == "\n":
                self.newline(k)
            k += 1
        if depth:
            raise MontyError("unterminated ${} interpolation", opened)
        return k

    def skip_string(self, k: int) -> int:
        """Past a string written inside an interpolation, starting after its
        opening quote. Either brace may appear in there without meaning one,
        so the depth count has to step over the whole thing."""
        while k < self.n:
            e = self.src[k]
            if e == "\\":
                k += 1
            elif e == '"':
                return k + 1
            elif e == "\n":
                self.newline(k)
            k += 1
        return k


def _scan(src: str) -> _Scanner:
    scanner = _Scanner(src)
    while scanner.i < scanner.n:
        scanner.step()
    return scanner


def lex(src: str) -> list[Token]:
    scanner = _scan(src)
    scanner.emit("EOF", None, scanner.n)
    return scanner.toks


def comments(src: str) -> list[tuple[int, str]]:
    """Every remark in the source, with the line it was written on. Doc
    comments are absent: they are tokens, and the parser hangs them on the
    declaration below. A # inside a string is text, which is why this comes
    from the lexer rather than a scan of the lines."""
    return _scan(src).comments
