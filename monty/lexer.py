from dataclasses import dataclass

from .errors import MontyError

KEYWORDS = {
    "let", "fn", "if", "else", "for", "in", "return",
    "true", "false", "missing", "and", "or", "not",
}

TWO_CHAR = {"==", "!=", "<=", ">=", "->"}
ONE_CHAR = set("+-*/%<>=~@|(){}[],:.?")


@dataclass
class Token:
    kind: str  # NUM DUR STR NAME KW OP EOF
    value: object
    line: int
    col: int = 0


def lex(src: str) -> list[Token]:
    toks: list[Token] = []
    i, line = 0, 1
    line_start = 0
    n = len(src)

    def col(at: int) -> int:
        return at - line_start + 1

    while i < n:
        c = src[i]
        if c == "\n":
            line += 1
            i += 1
            line_start = i
        elif c in " \t\r":
            i += 1
        elif c == "#":
            while i < n and src[i] != "\n":
                i += 1
        elif c.isdigit() or (c == "." and i + 1 < n and src[i + 1].isdigit()):
            start = i
            j = i
            while j < n and (src[j].isdigit() or src[j] == "."):
                j += 1
            text = src[i:j]
            if text.count(".") > 1:
                raise MontyError(f"bad number {text!r}", line)
            value = float(text)
            # A trailing `s` makes a duration literal, as in 3.5s.
            if j < n and src[j] == "s" and not (j + 1 < n and (src[j + 1].isalnum() or src[j + 1] == "_")):
                toks.append(Token("DUR", value, line, col(start)))
                j += 1
            else:
                toks.append(Token("NUM", value, line, col(start)))
            i = j
        elif c == '"':
            start = i
            start_line, start_col = line, col(i)
            j = i + 1
            out = []
            while j < n and src[j] != '"':
                if src[j] == "\\" and j + 1 < n:
                    esc = src[j + 1]
                    out.append({"n": "\n", "t": "\t", '"': '"', "\\": "\\"}.get(esc, esc))
                    j += 2
                else:
                    if src[j] == "\n":
                        line += 1
                        line_start = j + 1
                    out.append(src[j])
                    j += 1
            if j >= n:
                raise MontyError("unterminated string", start_line)
            toks.append(Token("STR", "".join(out), start_line, start_col))
            i = j + 1
        elif c.isalpha() or c == "_":
            start = i
            j = i
            while j < n and (src[j].isalnum() or src[j] == "_"):
                j += 1
            word = src[i:j]
            toks.append(Token("KW" if word in KEYWORDS else "NAME", word, line, col(start)))
            i = j
        elif src[i : i + 2] in TWO_CHAR:
            toks.append(Token("OP", src[i : i + 2], line, col(i)))
            i += 2
        elif c in ONE_CHAR:
            toks.append(Token("OP", c, line, col(i)))
            i += 1
        else:
            raise MontyError(f"unexpected character {c!r}", line)
    toks.append(Token("EOF", None, line, col(n)))
    return toks
