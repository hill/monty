"""Every program in tests/golden/ against its recorded output, byte for byte.

One file per language area, and the errors are corpus entries too, because
what an error says is part of the surface. `MONTY_GOLDEN=regen just test`
rewrites the .out files, so a deliberate change is reviewed as a diff.
"""

from pathlib import Path

import pytest
from conftest import golden

GOLDEN = Path(__file__).parent / "golden"
CASES = sorted(GOLDEN.glob("*.mt"))


@pytest.mark.parametrize("path", CASES, ids=lambda p: p.stem)
def test_golden_output(path, transcript):
    golden(path, transcript(path), path.with_suffix(".out"))


def test_the_corpus_is_not_empty():
    # A glob that matches nothing turns this whole file into a silent pass.
    assert len(CASES) >= 20


# A parse error cannot be a corpus file. `monty test` and `monty fmt` walk
# every .mt in the project, so a deliberately broken one breaks both.
PARSE_ERRORS = [
    ("let x = (1 + 2", "expected ')' before the end of the file"),
    ("let x = ", "unexpected end of file"),
    ("let = 1", "expected a name"),
    ("fn f( {", "expected a field name"),
    ("if true", "expected '{'"),
    ("for x [1] { }", "expected 'in'"),
    ("x = = 1", "unexpected"),
    ("[1, 2", "unexpected end of file"),
    ("{a: 1", "expected a field name"),
    ("f(1, 2", "unexpected end of file"),
    ("match 1 {", "expected"),
    ("type = num", "expected a type name"),
    ("fn f() { return", "unterminated block"),
    ("x.", "expected a name"),
    ("use x", "a use wants a path in quotes"),
]


@pytest.mark.parametrize(("src", "message"), PARSE_ERRORS, ids=lambda v: v[:20])
def test_parse_errors_say_what_was_expected(src, message):
    from monty.errors import MontyError
    from monty.parser import parse

    with pytest.raises(MontyError) as caught:
        parse(src)
    assert message in caught.value.message
