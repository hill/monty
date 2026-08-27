"""The formatter against the parser, over whole programs.

test_format.py proves this for single expressions. Here the input is every
real program in the repository, which is the only corpus wide enough to
reach the statement forms, the doc comments and the type syntax.

Two properties. Formatting preserves the tree, so nothing the parser saw is
lost or invented. Formatting a second time changes nothing, so the output
is a fixed point and `monty fmt` is safe to run in a loop.
"""

from dataclasses import fields, is_dataclass
from pathlib import Path

import pytest

from monty.format import format_source
from monty.parser import parse

ROOT = Path(__file__).parent.parent
PROGRAMS = (
    sorted((ROOT / "tests" / "golden").glob("*.mt"))
    + sorted((ROOT / "tests" / "golden" / "lib").glob("*.mt"))
    + sorted((ROOT / "examples").glob("*.mt"))
    + sorted((ROOT / "std").glob("*.mt"))
    + sorted((ROOT / "web").glob("*.mt"))
)
# These are corpus entries precisely because they do not parse.
UNPARSEABLE = {"error_parse"}
CASES = [p for p in PROGRAMS if p.stem not in UNPARSEABLE]


def shape(node) -> str:
    """The tree as text, with positions left out. Formatting moves every
    line and column, so comparing those would only prove the input was
    already formatted."""
    if is_dataclass(node):
        inner = ", ".join(
            f"{f.name}={shape(getattr(node, f.name))}"
            for f in fields(node)
            if f.name not in ("line", "col")
        )
        return f"{type(node).__name__}({inner})"
    if isinstance(node, (list, tuple)):
        return "[" + ", ".join(shape(x) for x in node) + "]"
    if isinstance(node, dict):
        return "{" + ", ".join(f"{k}: {shape(v)}" for k, v in node.items()) + "}"
    return repr(node)


@pytest.mark.parametrize("path", CASES, ids=lambda p: p.stem)
def test_formatting_preserves_the_tree(path):
    source = path.read_text()
    once = format_source(source)
    assert shape(parse(once)) == shape(parse(source))


@pytest.mark.parametrize("path", CASES, ids=lambda p: p.stem)
def test_formatting_reaches_a_fixed_point(path):
    once = format_source(path.read_text())
    assert format_source(once) == once


@pytest.mark.parametrize("path", CASES, ids=lambda p: p.stem)
def test_formatted_programs_still_check(path):
    """A reformat that moved a statement out of its scope would parse and
    round-trip, and only the checker would notice."""
    from monty.check import Checker

    original = Checker(path=path).check_program(parse(path.read_text()))
    formatted = Checker(path=path).check_program(parse(format_source(path.read_text())))
    assert [d.message for d in formatted.diags] == [d.message for d in original.diags]


def test_the_corpus_covers_the_repository():
    assert len(CASES) >= 30
