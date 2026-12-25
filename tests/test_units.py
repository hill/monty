"""What the checker says about units. What they do to a value, which is
nothing, is in tests/units.mt."""

import pytest
from conftest import errors

from monty.format import format_source
from monty.mentat import Mentat
from monty.types import quantity, record
from monty.validate import json_schema

SETUP = """let x: num[m] = 2
let y: num[mm] = 5
type P[F] = {frame: F, x: num[m]}
fn at[F: lit](frame: F, x: num[m]) -> P[F] {
  return {frame: frame, x: x}
}
"""


@pytest.mark.parametrize("line, message", [
    ("x + y", "cannot + num[m] and num[mm]"),
    ("x + 1", "cannot + num[m] and num"),
    ("x < 3", "cannot < num[m] and num"),
    ("x * 3s", "cannot * num[m] and dur"),
    ("[x, y]", "list elements must share a type"),
    ("max(x, y)", "max wants num[m], got num[mm]"),
    ("x near y", "near wants num[m]"),
    ("let z: num[mm] = x", "let z wants num[mm], got num[m]"),
    ("let z = x as num[mm]", "as does not convert num[m] to num[mm]"),
    ("let z = Column([x]) as Column[num[mm]]", "as does not convert"),
    ('at("base", 1)', "argument wants num[m], got num"),
    ('let p: P["tool"] = at("base", x)', 'let p wants {frame: "tool"'),
    ("let f = str(3)\nat(f, x)", "F wants one written-out string, got str"),
    ("let z: num[P] = 1", "P is a type"),
])
def test_a_unit_that_does_not_fit_is_refused(line, message):
    assert any(message in e for e in errors(SETUP + line)), errors(SETUP + line)


@pytest.mark.parametrize("line", [
    'let p: P["base"] = {frame: "base", x: 1}',
    "let t: Table[{x: num[m], y: num[m]?}] = Table([{x: 1, y: 2}])",
    "let t: Table[{x: num[m]}] = Table({x: [1, 2]})",
    "type Arm = {reach: num[m] where it > 0.5}",
    "fn f(limit: num[rad] = 1.5) -> num[rad] {\n  return limit\n}",
    "x near x within 0.1",
    "let z: num[m]? = 1\nz ?? 0",
])
def test_a_written_out_number_takes_the_unit_beside_it(line):
    assert errors(SETUP + line) == []


def test_units_are_written_back_the_same_way():
    source = "type A = {a: num[m/s^2], b: num[1/s], c: num[N*m]?}\n"
    assert "a: num[m/s^2],\n  b: num[1/s],\n  c: num[N*m]?" in format_source(source)


def test_a_model_is_told_the_unit():
    ask = Mentat.from_source("let a: num[m/s] = 1\nlet h: num[m/s] = ?\n")
    hole = ask.ask({"ask": "holes", "path": "main.mt"})["holes"][0]
    assert hole["type_data"]["unit"] == "m/s"
    schema = json_schema(record({"v": quantity([("m", 1), ("s", -1)])}))
    assert schema["properties"]["v"] == {"type": "number", "description": "in m/s"}
