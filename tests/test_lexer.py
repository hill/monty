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
    "let", "fn", "if", "else", "for", "while", "in", "return", "break", "continue",
    "true", "false", "missing", "and", "or", "not",
    "type", "as", "yield", "test", "assert", "use", "native", "foreign",
    "match",
]
SOFT = ["to", "near", "within", "where"]
TWO_CHAR = ["==", "!=", "<=", ">=", "->", "??", "=>", "|>"]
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


@pytest.mark.parametrize("word", SOFT)
def test_a_soft_keyword_lexes_as_a_name(word):
    """These four only ever follow a complete expression, so the parser
    picks them out by spelling and they stay usable as names."""
    assert only(word) == Token("NAME", word, 1, 1)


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


def test_the_pipe_beats_the_bar_it_starts_with():
    assert values("a |> f") == ["a", "|>", "f"]
    assert values("a | b") == ["a", "|", "b"]
    assert values("a || b") == ["a", "|", "|", "b"]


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


# ---- string interpolation --------------------------------------------


def test_a_string_with_interpolation_splits_into_parts():
    parts = only('"a${x}b"').value
    assert parts[0] == ("text", "a")
    assert parts[1][:2] == ("expr", "x")
    assert parts[2] == ("text", "b")


def test_a_string_with_no_interpolation_is_a_plain_STR_token():
    tok = only('"plain"')
    assert tok.kind == "STR"
    assert tok.value == "plain"


def test_a_string_with_interpolation_is_an_FSTR_token():
    assert only('"a${x}"').kind == "FSTR"


def test_a_bare_dollar_is_literal():
    assert only('"cost $5k"').value == "cost $5k"
    assert only('"just $"').value == "just $"
    assert only('"$ {spaced}"').value == "$ {spaced}"


def test_an_escaped_dollar_never_opens_an_interpolation():
    tok = only(r'"\${x}"')
    assert tok.kind == "STR"
    assert tok.value == "${x}"


def test_braces_are_just_braces():
    assert only('"{a} and {b}"').value == "{a} and {b}"


def test_adjacent_interpolations():
    parts = only('"${a}${b}"').value
    assert parts[0][:2] == ("expr", "a")
    assert parts[1][:2] == ("expr", "b")


def test_an_interpolation_may_hold_braces_and_quotes():
    parts = only('"${ {a: 1} }"').value
    assert parts[0][1].strip() == "{a: 1}"
    parts = only('"${ g("}") }"').value
    assert parts[0][1].strip() == 'g("}")'


def test_a_nested_template_interpolates():
    parts = only('"${"inner ${x}"}"').value
    assert parts[0][1] == '"inner ${x}"'


def test_a_brace_inside_a_string_inside_an_interpolation_does_not_close_it():
    assert only('"${ g("}") }"').value[0][1].strip() == 'g("}")'
    assert only('"${ g("a\\"}b") }"').value[0][1].strip() == 'g("a\\"}b")'


def test_a_stray_backslash_in_an_interpolation_is_left_to_the_sub_lexer():
    assert only('"${ a\\b }"').value[0][1].strip() == "a\\b"


def test_a_newline_inside_an_interpolation_advances_the_line_counter():
    toks = lex('"${\n  x\n}"\ny')
    assert toks[0].line == 1
    assert (toks[1].value, toks[1].line, toks[1].col) == ("y", 4, 1)


def test_a_newline_in_template_text_advances_the_line_counter():
    toks = lex('"a\nb${x}"\ny')
    assert toks[0].value[0] == ("text", "a\nb")
    assert (toks[1].line, toks[1].col) == (3, 1)


def test_a_newline_in_a_string_in_an_interpolation_advances_the_line_counter():
    toks = lex('"${ g("a\nb") }"\ny')
    assert (toks[1].value, toks[1].line, toks[1].col) == ("y", 3, 1)


def test_an_escape_in_template_text_reads_the_same_as_in_a_string():
    assert only(r'"a\tb日${x}"').value[0] == ("text", "a\tb日")


def test_a_string_left_open_inside_an_interpolation_is_reported():
    for src in ('"${ g(" }"', '"${ g("'):
        with pytest.raises(MontyError, match="unterminated"):
            lex(src)


def test_an_interpolation_carries_its_own_line_and_column():
    parts = only('"ab${x}"').value
    assert parts[1][2:] == (1, 6)


def test_the_f_prefix_teaches_the_new_form():
    with pytest.raises(MontyError, match="the f prefix is gone"):
        lex('f"old {x}"')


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


def test_comments_are_collected_with_their_lines_and_doc_comments_are_not():
    from monty.lexer import comments

    src = 'let a = "x ${f("#y")} z"  # real\n## a doc\nlet b = 2\n'

    assert comments(src) == [(1, "# real")]


def test_a_doc_comment_loses_one_leading_space_and_its_trailing_ones():
    assert only("##  two spaces").value == " two spaces"
    assert only("##trailing   ").value == "trailing"
    assert only("##").value == ""


# ---- positions -------------------------------------------------------


def test_line_and_column_on_every_token_kind():
    src = 'let x = 1\n"s" 2s\n"${x}" name ## doc\n== ...'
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
        ('"${x} unclosed', "unterminated string"),
        ('f"old prefix"', "the f prefix is gone"),
        ('"${"', "unterminated ${} interpolation"),
        ('"${x"', "unterminated ${} interpolation"),
        ('"${}"', "empty ${} interpolation"),
        ('"${   }"', "empty ${} interpolation"),
        ('"unclosed', "unterminated string"),
        ('"trailing backslash \\', "a string ends with a backslash"),
        ('"\\q"', "unknown escape \\q"),
        ('"\\u12"', "\\u wants 4 hex digits"),
        ('"\\uzzzz"', "\\u wants 4 hex digits"),
        ('"\\x1"', "\\x wants 2 hex digits"),
        ("$", "unexpected character '$'"),
        ("!", "unexpected character '!'"),
        (";", "unexpected character ';'"),
        ("\\", "unexpected character '\\\\'"),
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
