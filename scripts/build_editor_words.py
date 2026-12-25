"""The word lists the editor grammars carry, derived from the Python that
defines them.

Vim, Emacs and TextMate cannot read monty's lexer, so each keeps its own copy
of the keywords, the type names and the builtins. Every copy had drifted. The
lists now live here and get written into the marked region of each file.

    uv run python scripts/build_editor_words.py

tests/test_editors.py compares the files against these lists, so adding a
builtin without rerunning this fails the suite.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from monty import check, ffi, lexer, parser, signatures

# Words the parser recognises by spelling in one position only. The lexer
# leaves them out of KEYWORDS so that a variable may still be called `to`.
SOFT_OPERATORS = ("fails", "near", "to", "where", "within")

# `struct` heads a declaration inside a foreign block and nowhere else.
SOFT_STORAGE = ("struct",)

# Every keyword, split the way a highlighter wants it. A file may merge
# groups but not invent a word, so a keyword added to the lexer and left out
# here stops this script rather than silently missing from three editors.
GROUPS = {
    "conditional": ("if", "else", "match"),
    "repeat": ("for", "while", "break", "continue"),
    "jump": ("return", "yield"),
    "statement": ("let", "test", "assert"),
    "storage": ("fn", "type", "use", "native", "foreign", *SOFT_STORAGE),
    "operator": ("and", "or", "not", "in", "as", *SOFT_OPERATORS),
    "boolean": ("true", "false"),
    "constant": ("missing",),
}

# `out` marks a C out parameter rather than naming a type, and it is far too
# ordinary a variable name to paint wherever it appears.
FFI_TYPES = (set(ffi.PARAM_TYPES) | set(ffi.RETURN_TYPES)) - {"out"}

TYPES = sorted(set(parser.TYPE_NAMES) | set(parser.WRAPPERS) | FFI_TYPES)
# Only the Rust build has these, and the editors serve both.
RUST_ONLY = {"beside"}
BUILTINS = sorted(set(check.BUILTINS) | RUST_ONLY)
METHODS = sorted({name for _, name in signatures.SIGNATURES})


def check_groups():
    """Every keyword lands in exactly one group, and no group carries a word
    the language does not have."""
    grouped = [w for words in GROUPS.values() for w in words]
    if len(grouped) != len(set(grouped)):
        raise SystemExit("a keyword appears in two groups")
    soft = set(SOFT_OPERATORS) | set(SOFT_STORAGE)
    if set(grouped) - soft != set(lexer.KEYWORDS):
        missing = sorted(set(lexer.KEYWORDS) - set(grouped))
        extra = sorted(set(grouped) - soft - set(lexer.KEYWORDS))
        raise SystemExit(f"GROUPS is out of step: missing {missing}, unknown {extra}")


def wrap(words, prefix: str, width: int = 88) -> str:
    """The words as lines, each opened with `prefix` and none over `width`."""
    lines, current = [], prefix
    for word in words:
        if len(current) + 1 + len(word) > width and current != prefix:
            lines.append(current)
            current = prefix
        current += (" " if current != prefix else "") + word
    lines.append(current)
    return "\n".join(lines)


def indented(words, indent: str, width: int = 76) -> str:
    """The words quoted and wrapped, every line at `indent`."""
    quoted = [f'"{w}"' for w in words]
    lines, current = [], ""
    for word in quoted:
        if current and len(indent) + len(current) + 1 + len(word) > width:
            lines.append(indent + current)
            current = ""
        current += (" " if current else "") + word
    lines.append(indent + current)
    return "\n".join(lines)


def splice(text: str, name: str, body: str, opener: str, closer: str) -> str:
    """The marked region called `name` replaced by `body`."""
    start, end = opener.format(name=name), closer.format(name=name)
    pattern = re.compile(
        re.escape(start) + r"\n.*?\n" + re.escape(end), re.DOTALL
    )
    if not pattern.search(text):
        raise SystemExit(f"no {name!r} marker to fill")
    return pattern.sub(lambda _: f"{start}\n{body}\n{end}", text)


VIM_OPEN = '" >>> generated: {name}'
VIM_CLOSE = '" <<< generated'


def vim_body() -> dict:
    return {
        "keywords": "\n".join([
            wrap(GROUPS["conditional"], "syn keyword montyConditional "),
            wrap(GROUPS["repeat"], "syn keyword montyRepeat "),
            wrap(GROUPS["jump"], "syn keyword montyStatement "),
            wrap(GROUPS["statement"], "syn keyword montyKeyword "),
            wrap(GROUPS["storage"], "syn keyword montyStorage "),
            wrap(GROUPS["operator"], "syn keyword montyOperator "),
            wrap(GROUPS["boolean"], "syn keyword montyBoolean "),
            wrap(GROUPS["constant"], "syn keyword montyConstant "),
        ]),
        "types": wrap(TYPES, "syn keyword montyType "),
        "builtins": wrap(BUILTINS, "syn keyword montyBuiltin "),
    }


EMACS_OPEN = ";; >>> generated: {name}"
EMACS_CLOSE = ";; <<< generated"


def defconst(name: str, words, doc: str) -> str:
    body = indented(words, "    ").lstrip()
    return f"(defconst monty--{name}\n  '({body})\n  \"{doc}\")"


def emacs_body() -> dict:
    control = GROUPS["conditional"] + GROUPS["repeat"]
    keywords = GROUPS["jump"] + GROUPS["statement"]
    constants = GROUPS["boolean"] + GROUPS["constant"]
    return {
        "keywords": "\n\n".join([
            defconst("keywords", keywords, "Words that introduce a statement."),
            defconst("storage", GROUPS["storage"], "Words that declare a name."),
            defconst("control", control, "Words that branch or loop."),
            defconst("operators", GROUPS["operator"], "Words that operate on values."),
            defconst("constants", constants, "Literal values written as words."),
        ]),
        "types": defconst("types", TYPES, "Types the language supplies."),
        "builtins": defconst("builtins", BUILTINS, "Functions available without an import."),
    }


SCM_OPEN = "; >>> generated: {name}"
SCM_CLOSE = "; <<< generated"


def scm_body() -> dict:
    return {
        "builtins": (
            "(call\n"
            "  function: (identifier) @function.builtin\n"
            "  (#any-of? @function.builtin\n"
            f"{indented(BUILTINS, '    ')}))"
        ),
        "types": (
            "((type_identifier) @type.builtin\n"
            "  (#any-of? @type.builtin\n"
            f"{indented(TYPES, '    ')}))"
        ),
        # The grammar tells a method call from an attribute, so a name is
        # only tested here when it really is one, and a user method of the
        # same spelling as a standard one is the only thing this can catch
        # wrongly.
        "methods": (
            "(method_call\n"
            "  method: (identifier) @function.builtin\n"
            "  (#any-of? @function.builtin\n"
            f"{indented(METHODS, '    ')}))"
        ),
    }


def alternation(words) -> str:
    return "|".join(words)


def rewrite_tmlanguage(path: Path) -> str:
    """TextMate grammars are JSON, which carries no comments, so the marker
    is the repository key each list belongs to."""
    data = json.loads(path.read_text())
    repo = data["repository"]
    scopes = {
        "keyword.control.monty": (
            GROUPS["conditional"] + GROUPS["repeat"] + GROUPS["jump"]
            + ("in", "assert")
        ),
        "storage.type.monty": GROUPS["storage"] + ("let", "test"),
        "keyword.operator.logical.monty": tuple(
            w for w in GROUPS["operator"] if w not in ("in",)
        ),
    }
    for pattern in repo["keyword"]["patterns"]:
        words = scopes[pattern["name"]]
        pattern["match"] = rf"\b({alternation(words)})\b"
    repo["constant"]["match"] = rf"\b({alternation(GROUPS['boolean'] + GROUPS['constant'])})\b"
    repo["type"]["match"] = rf"\b({alternation(TYPES)})\b"
    repo["builtin"]["match"] = rf"\b({alternation(BUILTINS)})(?=\s*\()"
    return json.dumps(data, indent=2) + "\n"


FILES = {
    "editors/vim/syntax/monty.vim": (vim_body, VIM_OPEN, VIM_CLOSE),
    "editors/emacs/monty-mode.el": (emacs_body, EMACS_OPEN, EMACS_CLOSE),
    "editors/tree-sitter-monty/queries/highlights.scm": (scm_body, SCM_OPEN, SCM_CLOSE),
}

TMLANGUAGE = "editors/vscode/syntaxes/monty.tmLanguage.json"


def rendered() -> dict:
    """Every file this script owns, mapped to what it should contain."""
    out = {}
    for name, (body, opener, closer) in FILES.items():
        path = ROOT / name
        text = path.read_text()
        for region, filling in body().items():
            text = splice(text, region, filling, opener, closer)
        out[name] = text
    out[TMLANGUAGE] = rewrite_tmlanguage(ROOT / TMLANGUAGE)
    return out


def main() -> int:
    check_groups()
    for name, text in rendered().items():
        path = ROOT / name
        if path.read_text() == text:
            continue
        path.write_text(text)
        print(f"wrote {name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
