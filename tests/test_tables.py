"""What the checker says about tables. The behaviour of the values is in
tests/tables.mt, which any implementation of monty can run."""

import pytest
from conftest import diags, errors

from monty.interp import Interpreter
from monty.mentat import Mentat

SETUP = 'type B = {x: num, tag: str}\nlet t: Table[B] = Table([{x: 1, tag: "a"}])\n'


@pytest.mark.parametrize(
    "line, message",
    [
        ("for r in t {\n  r.x = 2\n}", "this write would be lost"),
        ("let c = t.x\nc[0] = 1", "a column cannot be written to"),
        ("t.y", "table has no column 'y'"),
        ("t.x + [1]", "cannot + Column[num] and num[]"),
        ("t.tag * 2", "cannot * str and num"),
        ("t.x = 3", "x wants a column or a list, got num"),
        ("t.with(z: 1)", "with's z wants a column or a list"),
        ("if t.x > 0 { }", "a condition wants one"),
        ("assert t.x == t.x", "a condition wants one"),
        ("let u: Table[num] = Table()", "rows must be records"),
        ("let u: Table[{x: num where it > 0}] = Table([{x: -1}])", "let u wants {x: num where it > 0}"),
        ("true and t.x > 0", "and wants its column on the left, got bool"),
        ("let xs: num[] = t.x", "wants num[], got Column[num]"),
    ],
)
def test_a_mistake_is_caught_before_the_run(line, message):
    assert any(message in found for found in errors(SETUP + line)), errors(SETUP + line)


def test_an_unknown_column_names_the_real_ones():
    assert diags(SETUP + "t.y")[0].hint == "columns: tag, x"


@pytest.mark.parametrize("line", [
    "let u: Table[{x: num?}] = Table([{x: 1}])",
    "let u: Table[{x: num where it > 0}] = Table([{x: 1}])\nprint(u.x.sum())",
    "let c: Column[num?] = t.x",
    "fn total(c: Column[num]) -> num {\n  return c.sum()\n}\ntotal(t.x)",
])
def test_what_should_type_does(line):
    assert errors(SETUP + line) == []


def test_a_long_column_prints_its_head():
    shown = Interpreter().run("Table({x: range(100)})").monty_repr()
    assert shown == "Table{x: [0, 1, 2, 3, 4, 5, ... 94 more]}"


def test_mentat_offers_a_tables_columns():
    from_source = Mentat.from_source(SETUP + "let h: Column[num] = ?\n")
    answer = from_source.ask({"ask": "fits", "path": "main.mt", "at": "h/value"})
    assert "t.x" in [candidate["expression"] for candidate in answer["candidates"]]
