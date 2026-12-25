"""## doc comments: attachment, references, doctests and monty doc."""

import pytest
from conftest import diags, write

from monty import cli
from monty.errors import MontyError
from monty.format import format_source
from monty.mttest import test_project as run_project
from monty.parser import parse

# attachment


def test_doc_blocks_attach_to_the_following_declaration():
    node = parse('## Adds one.\n##\n## More prose.\nfn inc(n: num) -> num { return n + 1 }')[0]
    assert node.doc == "Adds one.\n\nMore prose."
    assert node.doc_line == 1


def test_docs_attach_to_let_and_type_too():
    assert parse("## A count.\nlet n = 1")[0].doc == "A count."
    assert parse("## A pair.\ntype P = {a: num, b: num}")[0].doc == "A pair."


def test_a_floating_doc_block_is_an_error():
    with pytest.raises(MontyError, match="doc comment sits on"):
        parse("## lost\nprint(1)")


def test_a_trailing_double_hash_is_a_plain_comment():
    assert parse("let n = 1  ## not a doc")[0].doc is None


# references


def test_doc_references_resolve_against_scope_builtins_and_params():
    assert diags(
        "## Doubles [n] with [mean], [take], [Image], [match] and [@],\n"
        "## then calls [helper].\n"
        "fn double(n: num) -> num { return helper(n) }\n"
        "fn helper(n: num) -> num { return n * 2 }"
    ) == []


def test_an_unknown_doc_reference_fails_with_the_closest_name():
    found = diags("## Uses [mena].\nfn f(n: num) -> num { return n }")
    assert "doc reference [mena] is unknown" in found[0].message
    assert found[0].hint == "[mean]"


def test_a_unit_or_an_index_in_an_example_is_not_a_reference():
    source = "## Turns.\n##\n##     let a = xs[i] as num[deg]\nfn turn(x: num) -> num { return x }"
    assert diags(source) == []


def test_markdown_links_are_not_references():
    assert diags("## See [the notes](https://example.org).\nlet n = 1") == []


# doctests


def test_doctests_run_and_fail_loudly(tmp_path, monkeypatch, capsys):
    write(
        tmp_path,
        "inc.mt",
        "## Adds one.\n##\n##   inc(1)  #=> 2\n##   inc(41)  #=> 41\n"
        "fn inc(n: num) -> num {\n  return n + 1\n}\n",
    )
    monkeypatch.chdir(tmp_path)
    assert run_project(None) == 1
    captured = capsys.readouterr()
    assert "1 passed, 1 failed" in captured.out
    assert "doc inc(41)" in captured.err
    assert "expected 41" in captured.err
    assert "got      42" in captured.err


def test_a_file_with_only_docs_and_no_examples_is_not_executed(tmp_path, monkeypatch, capsys):
    write(tmp_path, "quiet.mt", '## A note on [greet].\nfn greet() -> str { return "hi" }\nprint(greet())\n')
    monkeypatch.chdir(tmp_path)
    assert run_project(None) == 0
    assert "no tests found" in capsys.readouterr().out


def test_doctests_are_seeded_stably(tmp_path, monkeypatch, capsys):
    src = "## A sample.\n##\n##   mean(gauss(10, 2))  #=> {answer}\nlet g = 1\n"
    write(tmp_path, "a.mt", src.replace("{answer}", "10"))
    monkeypatch.chdir(tmp_path)
    run_project(None)
    got = [line for line in capsys.readouterr().err.splitlines() if "got" in line]
    answer = got[0].split()[-1] if got else "10"
    write(tmp_path, "a.mt", src.replace("{answer}", answer))
    assert run_project(None) == 0


# formatting and monty doc


def test_doc_blocks_format_verbatim():
    source = "## Adds one to [n].\n##\n##   inc(1)  #=> 2\nfn inc(n: num) -> num {\n  return n + 1\n}\n"
    assert format_source(source) == source


def test_monty_doc_prints_public_signatures(tmp_path, capsys):
    path = write(
        tmp_path,
        "lib.mt",
        "## Adds one.\nfn inc(n: num) -> num { return n + 1 }\n"
        "fn _private() -> num { return 0 }\n"
        "## A currency.\ntype C = \"USD\" or \"AUD\"\n",
    )
    assert cli._doc_file(path) == 0
    out = capsys.readouterr().out
    assert "fn inc(n: num) -> num" in out
    assert "Adds one." in out
    assert "_private" not in out
    assert "type C" in out


def test_json_and_text_signatures_never_drift(capsys):
    """The whole reason docs.signature was extracted: what a terminal prints
    and what a page renders must be the same string."""
    from pathlib import Path

    from monty import docs
    from monty.cli import _doc_file

    _doc_file(Path("sys/sys.mt"))
    printed = capsys.readouterr().out
    for entry in docs.entries(Path("sys/sys.mt").read_text()):
        assert entry.signature in printed


def test_package_docs_cover_every_public_name():
    """Parsing and checking must agree on what a package exports."""
    from pathlib import Path

    from monty import docs
    from monty.modules import Loader

    pkg = docs.package("sys")
    checked = {n for n in Loader().check("sys", Path.cwd() / "-").values}
    assert {e.name for e in pkg.entries} == checked


def test_every_builtin_is_documented():
    """monty/builtins.mt is the written form of the builtin table. Adding a
    builtin without describing it fails here, which is the only mechanism that
    will actually hold."""
    from pathlib import Path

    from monty import docs
    from monty.check import BUILTINS

    described = {e.name for e in docs.entries(Path("monty/builtins.mt").read_text())}
    assert described == set(BUILTINS), {
        "undocumented": sorted(set(BUILTINS) - described),
        "not a builtin": sorted(described - set(BUILTINS)),
    }


def test_builtin_signatures_match_the_checker():
    """Where the checker's table records its own types, the declaration in
    builtins.mt must agree with it."""
    from pathlib import Path

    from monty import docs
    from monty.check import BUILTINS
    from monty.types import pretty_type

    declared = {e.name: e for e in docs.entries(Path("monty/builtins.mt").read_text())}
    for name, handler in BUILTINS.items():
        if not hasattr(handler, "ret"):
            continue  # hand-written handler, no recoverable signature
        entry = declared[name]
        assert entry.signature.endswith(f"-> {pretty_type(handler.ret)}"), (
            f"{name}: builtins.mt says {entry.signature!r}, "
            f"checker returns {pretty_type(handler.ret)}"
        )


def test_the_builtin_subsets_name_builtins_only():
    """The pure predicates and the notebook's effectful calls are views of
    the one builtin table, so a name in either has to be in it."""
    from monty.cells import EFFECTFUL_CALLS
    from monty.check import BUILTINS, PURE_PRED_BUILTINS

    assert PURE_PRED_BUILTINS <= set(BUILTINS)
    assert EFFECTFUL_CALLS <= set(BUILTINS)
