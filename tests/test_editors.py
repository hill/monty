"""The editor grammars carry the language's vocabulary by hand.

Vim, Emacs, TextMate and the tree-sitter queries each keep their own copy of
the keywords, the type names, the builtins and the method names. These tests
hold every copy to what scripts/build_editor_words.py derives from the Python,
so a builtin added without rerunning that script fails here rather than in an
editor months later.
"""

import importlib.util
import json
import re
from pathlib import Path

import pytest

ROOT = Path(__file__).parent.parent


def load_script():
    spec = importlib.util.spec_from_file_location(
        "build_editor_words", ROOT / "scripts" / "build_editor_words.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


words = load_script()


def test_the_keyword_groups_cover_the_lexer():
    words.check_groups()


@pytest.mark.parametrize("name", sorted(words.rendered()))
def test_the_word_lists_are_the_generated_ones(name):
    assert (ROOT / name).read_text() == words.rendered()[name], (
        f"{name} has drifted: run uv run python scripts/build_editor_words.py"
    )


def test_the_lists_are_not_empty():
    """A failed import would render every list empty and every file would
    still agree with itself."""
    assert len(words.BUILTINS) > 20
    assert len(words.TYPES) > 10
    assert len(words.METHODS) > 20


def test_the_tree_sitter_grammar_models_string_interpolation():
    """`f"..."` is gone from the language, and `${}` opens an interpolation
    in every string."""
    grammar = (ROOT / "editors" / "tree-sitter-monty" / "grammar.js").read_text()
    assert "fstring" not in grammar
    assert "'${'" in grammar
    scanner = (ROOT / "editors" / "tree-sitter-monty" / "src" / "scanner.c").read_text()
    assert "FSTRING_CONTENT" not in scanner
    assert "'$'" in scanner


def test_the_regex_grammars_interpolate_on_a_dollar_brace():
    vim = (ROOT / "editors" / "vim" / "syntax" / "monty.vim").read_text()
    assert re.search(r"start=.\\\$\{", vim)
    textmate = (ROOT / "editors" / "vscode" / "syntaxes" / "monty.tmLanguage.json").read_text()
    assert "\\\\$\\\\{" in textmate


def test_every_grammar_knows_the_bitwise_operators():
    editors = ROOT / "editors"
    grammar = (editors / "tree-sitter-monty" / "grammar.js").read_text()
    for operator in ("'^'", "'&'", "'<<'", "'>>'", "'~'"):
        assert operator in grammar
    highlights = (editors / "tree-sitter-monty" / "queries" / "highlights.scm").read_text()
    for operator in ('"^"', '"&"', '"<<"', '">>"'):
        assert operator in highlights
    vim = (editors / "vim" / "syntax" / "monty.vim").read_text()
    assert "<<" in vim and "^" in vim
    textmate = (editors / "vscode" / "syntaxes" / "monty.tmLanguage.json").read_text()
    assert "keyword.operator.bitwise.monty" in textmate


def test_every_grammar_has_a_doc_comment_scope():
    editors = ROOT / "editors"
    assert "doc_comment" in (editors / "tree-sitter-monty" / "grammar.js").read_text()
    assert "SpecialComment" in (editors / "vim" / "syntax" / "monty.vim").read_text()
    assert "font-lock-doc-face" in (editors / "emacs" / "monty-mode.el").read_text()
    textmate = (editors / "vscode" / "syntaxes" / "monty.tmLanguage.json").read_text()
    assert "comment.block.documentation.monty" in textmate


def test_tree_sitter_metadata_points_at_the_monty_repository():
    path = ROOT / "editors" / "tree-sitter-monty" / "tree-sitter.json"
    metadata = json.loads(path.read_text())["metadata"]

    assert metadata["links"]["repository"] == "https://github.com/hill/monty"
