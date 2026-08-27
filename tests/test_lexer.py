"""The lexer, on its own.

Everything downstream reads these tokens, so a mistake here surfaces as a
parser bug three files away. The tables are written out by hand rather than
imported from the lexer, so this checks the lexer against the spec instead
of against itself.
"""

import pytest

from monty.errors import MontyError
from monty.lexer import Token, lex

KEYWORDS = [
    "let", "fn", "if", "else", "for", "while", "in", "return", "break",
    "true", "false", "missing", "and", "or", "not",
    "type", "as", "where", "yield", "test", "assert", "use", "native", "foreign",
    "to", "match", "near", "within",
]
TWO_CHAR = ["==", "!=", "<=", ">=", "->", "??", "=>"]
ONE_CHAR = list("+-*/%<>=~@|(){}[],:.?&")


def kinds(src: str) -> list[str]:
    return [t.kind for t in lex(src)]


def values(src: str) -> list:
    return [t.value for t in lex(src)][:-1]


def only(src: str) -> Token:
    """The one token a source is expected to produce, EOF aside."""
    toks = lex(src)
    assert len(toks) == 2, f"{src!r} lexed as {[t.kind for t in toks]}"
    return toks[0]


# ---- the tables ----------------------------------------------------


@pytest.mark.parametrize("word", KEYWORDS)
def test_every_keyword_is_a_keyword(word):
    assert only(word) == Token("KW", word, 1, 1)


@pytest.mark.parametrize("word", KEYWORDS)
def test_a_keyword_with_a_suffix_is_a_name(word):
    assert only(word + "x").kind == "NAME"
    assert only("x" + word).kind == "NAME"
    assert only(word + "_").kind == "NAME"


@pytest.mark.parametrize("op", TWO_CHAR)
def test_every_two_character_operator_lexes_whole(op):
    assert only(op) == Token("OP", op, 1, 1)


@pytest.mark.parametrize("op", ONE_CHAR)
def test_every_one_character_operator_lexes(op):
    assert only(op) == Token("OP", op, 1, 1)


def test_the_three_character_operator_beats_the_shorter_ones():
    assert values("...") == ["..."]
    assert values("..") == [".", "."]
    assert values("....") == ["...", "."]


def test_a_longer_operator_wins_over_its_prefix():
    assert values("==") == ["=="]
    assert values("= =") == ["=", "="]
    assert values("->") == ["->"]
    assert values("- >") == ["-", ">"]
    assert values("??") == ["??"]
    assert values("?") == ["?"]


# ---- names, numbers and durations -----------------------------------


@pytest.mark.parametrize(
    "src", ["x", "_", "_x", "x1", "camelCase", "snake_case", "X", "__dunder__"]
)
def test_name_shapes(src):
    assert only(src) == Token("NAME", src, 1, 1)


@pytest.mark.parametrize(
    ("src", "want"),
    [("0", 0.0), ("1", 1.0), ("42", 42.0), ("3.5", 3.5), (".5", 0.5), ("1.", 1.0),
     ("007", 7.0), ("1000000", 1e6)],
)
def test_number_shapes(src, want):
    token = only(src)
    assert (token.kind, token.value) == ("NUM", want)


@pytest.mark.parametrize(
    ("src", "want"), [("1s", 1.0), ("90s", 90.0), ("0.5s", 0.5), (".25s", 0.25)]
)
def test_duration_shapes(src, want):
    token = only(src)
    assert (token.kind, token.value) == ("DUR", want)


def test_a_trailing_s_only_makes_a_duration_when_nothing_follows_it():
    # 3seconds is a number then a name; 3s. is a duration then a dot.
    assert [(t.kind, t.value) for t in lex("3seconds")[:-1]] == [
        ("NUM", 3.0),
        ("NAME", "seconds"),
    ]
    assert [(t.kind, t.value) for t in lex("3s_")[:-1]] == [("NUM", 3.0), ("NAME", "s_")]
    assert [(t.kind, t.value) for t in lex("3s.")[:-1]] == [("DUR", 3.0), ("OP", ".")]
    assert [(t.kind, t.value) for t in lex("3s)")[:-1]] == [("DUR", 3.0), ("OP", ")")]


def test_a_number_is_not_glued_to_the_name_after_it():
    assert kinds("1x") == ["NUM", "NAME", "EOF"]


# ---- strings ---------------------------------------------------------


@pytest.mark.parametrize(
    ("src", "want"),
    [
        ('""', ""),
        ('"a"', "a"),
        ('"a b"', "a b"),
        ('"\\n"', "\n"),
        ('"\\t"', "\t"),
        ('"\\r"', "\r"),
        ('"\\0"', "\0"),
        ('"\\""', '"'),
        ('"\\\\"', "\\"),
        ('"\\u65e5"', "日"),
        ('"\\x41"', "A"),
        ('"é"', "é"),
        ('"# not a comment"', "# not a comment"),
        ('"a\nb"', "a\nb"),
    ],
)
def test_string_shapes(src, want):
    token = only(src)
    assert (token.kind, token.value) == ("STR", want)


def test_a_multiline_string_advances_the_line_counter():
    toks = lex('"a\nb"\nx')
    assert toks[0].line == 1  # the string is reported where it opened
    assert toks[1].value == "x"
    assert toks[1].line == 3


# ---- f-strings -------------------------------------------------------


def test_an_fstring_splits_into_text_and_expression_parts():
    parts = only('f"a{x}b"').value
    assert parts[0] == ("text", "a")
    assert parts[1][:2] == ("expr", "x")
    assert parts[2] == ("text", "b")


def test_an_fstring_with_no_interpolation_is_one_text_part():
    assert only('f"plain"').value == [("text", "plain")]


def test_an_empty_fstring_has_no_parts():
    assert only('f""').value == []


def test_doubled_braces_are_literal_braces():
    assert only('f"{{a}}"').value == [("text", "{a}")]


def test_an_interpolation_may_hold_braces_and_quotes():
    parts = only('f"{ {a: 1} }"').value
    assert parts[0][1].strip() == "{a: 1}"
    parts = only('f"{ g("}") }"').value
    assert parts[0][1].strip() == 'g("}")'


def test_a_nested_fstring_interpolates():
    parts = only('f"{f"inner {x}"}"').value
    assert parts[0][1] == 'f"inner {x}"'


def test_a_brace_inside_a_string_inside_an_interpolation_does_not_close_it():
    assert only('f"{ g("}") }"').value[0][1].strip() == 'g("}")'
    assert only('f"{ g("a\\"}b") }"').value[0][1].strip() == 'g("a\\"}b")'


def test_a_stray_backslash_in_an_interpolation_is_left_to_the_sub_lexer():
    assert only('f"{ a\\b }"').value[0][1].strip() == "a\\b"


def test_a_newline_inside_an_interpolation_advances_the_line_counter():
    toks = lex('f"{\n  x\n}"\ny')
    assert toks[0].line == 1
    assert (toks[1].value, toks[1].line, toks[1].col) == ("y", 4, 1)


def test_a_newline_in_fstring_text_advances_the_line_counter():
    toks = lex('f"a\nb"\ny')
    assert toks[0].value == [("text", "a\nb")]
    assert (toks[1].line, toks[1].col) == (3, 1)


def test_a_newline_in_a_string_in_an_interpolation_advances_the_line_counter():
    toks = lex('f"{ g("a\nb") }"\ny')
    assert (toks[1].value, toks[1].line, toks[1].col) == ("y", 3, 1)


def test_an_escape_in_fstring_text_reads_the_same_as_in_a_string():
    assert only(r'f"a\tb日"').value == [("text", "a\tb日")]


def test_a_string_left_open_inside_an_interpolation_is_reported():
    for src in ('f"{ g(" }"', 'f"{ g("'):
        with pytest.raises(MontyError, match="unterminated interpolation"):
            lex(src)


def test_an_interpolation_carries_its_own_line_and_column():
    parts = only('f"ab{x}"').value
    assert parts[1][2:] == (1, 6)


def test_an_f_that_is_not_followed_by_a_quote_is_a_name():
    assert kinds("f") == ["NAME", "EOF"]
    assert kinds("f(x)") == ["NAME", "OP", "NAME", "OP", "EOF"]
    assert kinds("format") == ["NAME", "EOF"]


# ---- comments --------------------------------------------------------


def test_a_plain_comment_leaves_no_token():
    assert kinds("# nothing here") == ["EOF"]
    assert kinds("x # trailing") == ["NAME", "EOF"]


def test_a_line_leading_double_hash_is_a_doc_comment():
    assert only("## a doc") == Token("DOC", "a doc", 1, 1)
    assert only("  ## indented").kind == "DOC"


def test_a_double_hash_after_code_is_an_ordinary_comment():
    assert kinds("x ## not a doc") == ["NAME", "EOF"]


def test_a_doc_comment_loses_one_leading_space_and_its_trailing_ones():
    assert only("##  two spaces").value == " two spaces"
    assert only("##trailing   ").value == "trailing"
    assert only("##").value == ""


# ---- positions -------------------------------------------------------


def test_line_and_column_on_every_token_kind():
    src = 'let x = 1\n"s" 2s\nf"{x}" name ## doc\n== ...'
    got = [(t.kind, t.line, t.col) for t in lex(src)]
    assert got == [
        ("KW", 1, 1),
        ("NAME", 1, 5),
        ("OP", 1, 7),
        ("NUM", 1, 9),
        ("STR", 2, 1),
        ("DUR", 2, 5),
        ("FSTR", 3, 1),
        ("NAME", 3, 8),
        ("OP", 4, 1),
        ("OP", 4, 4),
        ("EOF", 4, 7),
    ]


def test_columns_restart_on_each_line():
    assert [t.col for t in lex("a\nb\nc")[:-1]] == [1, 1, 1]


def test_whitespace_moves_the_column_without_making_a_token():
    assert only("   \t x").col == 6


def test_carriage_returns_are_whitespace():
    assert kinds("a\r\nb") == ["NAME", "NAME", "EOF"]


def test_the_eof_token_lands_past_the_last_character():
    assert lex("abc")[-1] == Token("EOF", None, 1, 4)
    assert lex("")[-1] == Token("EOF", None, 1, 1)


# ---- the error paths -------------------------------------------------


@pytest.mark.parametrize(
    ("src", "message"),
    [
        ("1.2.3", "bad number '1.2.3'"),
        ('f"unclosed', "unterminated f-string"),
        ('f"a}b"', "single '}' in f-string"),
        ('f"a{b}', "unterminated f-string"),
        ('f"{"', "unterminated interpolation in f-string"),
        ('f"{x"', "unterminated interpolation in f-string"),
        ('f"{}"', "empty interpolation in f-string"),
        ('f"{   }"', "empty interpolation in f-string"),
        ('"unclosed', "unterminated string"),
        ('"trailing backslash \\', "a string ends with a backslash"),
        ('"\\q"', "unknown escape \\q"),
        ('"\\u12"', "\\u wants 4 hex digits"),
        ('"\\uzzzz"', "\\u wants 4 hex digits"),
        ('"\\x1"', "\\x wants 2 hex digits"),
        ("$", "unexpected character '$'"),
        ("!", "unexpected character '!'"),
        (";", "unexpected character ';'"),
        ("^", "unexpected character '^'"),
        ("'", "unexpected character \"'\""),
    ],
)
def test_error_paths(src, message):
    with pytest.raises(MontyError) as caught:
        lex(src)
    assert message in caught.value.message


def test_an_escape_error_carries_a_hint():
    with pytest.raises(MontyError) as caught:
        lex('"\\q"')
    assert "\\\\" in caught.value.hint


def test_an_error_reports_the_line_it_happened_on():
    with pytest.raises(MontyError) as caught:
        lex("a\nb\n1.2.3")
    assert caught.value.line == 3


def test_an_unterminated_string_reports_where_it_opened():
    with pytest.raises(MontyError) as caught:
        lex('a\n"still open\nand on')
    assert caught.value.line == 2


# ---- whole programs --------------------------------------------------


def test_an_empty_source_is_just_eof():
    assert kinds("") == ["EOF"]
    assert kinds("   \n\n  ") == ["EOF"]
    assert kinds("# only a comment") == ["EOF"]


def test_the_lexer_and_the_table_above_agree():
    from monty.lexer import KEYWORDS as declared

    assert sorted(declared) == sorted(KEYWORDS)


def test_the_tree_sitter_grammar_knows_the_same_keywords():
    """An editor that lexes `near` as a name highlights it wrong and, worse,
    parses the expression around it into a different shape."""
    import re
    from pathlib import Path

    editors = Path(__file__).parent.parent / "editors" / "tree-sitter-monty"
    grammar = (editors / "grammar.js").read_text()
    block = re.search(r"const KEYWORDS = \[(.*?)\];", grammar, re.DOTALL)
    assert block, "grammar.js no longer declares KEYWORDS"
    assert sorted(re.findall(r"'([a-z]+)'", block.group(1))) == sorted(KEYWORDS)


def test_a_realistic_program_lexes_to_the_expected_shape():
    src = 'fn f(x: num) -> num {\n  return x ?? 0\n}\n'
    assert kinds(src) == [
        "KW", "NAME", "OP", "NAME", "OP", "NAME", "OP", "OP", "NAME", "OP",
        "KW", "NAME", "OP", "NUM",
        "OP",
        "EOF",
    ]
