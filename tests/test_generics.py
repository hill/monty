"""User-defined generics: fn head[T], type Pair[T], rank-1 instantiation."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.parser import parse


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


HEAD = "fn head[T](xs: T[]) -> T {\n  return xs[0]\n}\n"
PAIR = "type Pair[T] = {first: T, second: T}\n"


def test_generic_fn_instantiates_per_use(run):
    src = HEAD + 'head([1, 2]) + len(head([["a"], ["b"]]))'
    assert run(src) == 2.0


def test_two_instantiations_in_one_program():
    src = HEAD + 'let a: num = head([1])\nlet b: str = head(["x"])'
    assert errors(src) == []


def test_instantiations_do_not_leak():
    src = HEAD + 'let a: num = head(["x"])'
    assert "wants num" in errors(src)[0]


def test_generic_alias(run):
    src = PAIR + "let p: Pair[num] = {first: 1, second: 2}\np.first + p.second"
    assert run(src) == 3.0


def test_generic_alias_as_conversion(run):
    src = PAIR + 'json_text("{\\"first\\": 3, \\"second\\": 4}") as Pair[num]'
    assert run(src) == {"first": 3.0, "second": 4.0}


def test_generic_fn_over_alias(run):
    src = (
        PAIR
        + "fn swap[T](p: Pair[T]) -> Pair[T] {\n"
        "  return {first: p.second, second: p.first}\n"
        "}\n"
        'swap({first: "a", second: "b"})'
    )
    assert run(src) == {"first": "b", "second": "a"}


def test_generic_generator(run):
    src = (
        "fn each[T](xs: T[]) -> Stream[T] {\n"
        "  for x in xs {\n"
        "    yield x\n"
        "  }\n"
        "}\n"
        "let got = []\n"
        'for s in each(["a", "b"]).take(1) {\n'
        "  got = got + [s]\n"
        "}\n"
        "got"
    )
    assert run(src) == ["a"]


def test_generic_fn_as_value():
    src = (
        "fn ident[T](x: T) -> T {\n  return x\n}\n"
        "let xs = [1, 2]\n"
        "let ys: num[] = xs.map(ident)"
    )
    assert errors(src) == []


def test_tyvars_are_opaque_in_the_body():
    src = "fn bad[T](x: T) -> num {\n  return x + 1\n}"
    assert "cannot +" in errors(src)[0]


def test_alias_needs_its_arguments():
    src = PAIR + "let p: Pair = {first: 1, second: 2}"
    assert "wants 1 type argument" in errors(src)[0]


def test_alias_arity_checks():
    src = PAIR + "let p: Pair[num, str] = {first: 1, second: 2}"
    assert "wants 1 type arguments, got 2" in errors(src)[0]


def test_non_generic_alias_takes_no_arguments():
    src = "type Box = {n: num}\nlet b: Box[num] = {n: 1}"
    assert "not generic" in errors(src)[0]


def test_as_type_parameter_is_refused():
    src = 'fn f[T](x: Json) -> T {\n  return x as T\n}'
    assert "concrete type" in errors(src)[0]


def test_generic_signature_pretty():
    from monty.types import pretty_type

    checker = Checker()
    checker.check_program(parse(HEAD))
    assert pretty_type(checker.module["head"].type) == "fn[T](xs: T[]) -> T"


def test_generics_format_round_trip():
    src = (
        "type Pair[T] = {\n"
        "  first: T,\n"
        "  second: T,\n"
        "}\n"
        "\n"
        "fn head[T](xs: T[]) -> T {\n"
        "  return xs[0]\n"
        "}\n"
        "\n"
        "fn swap[T](p: Pair[T]) -> Pair[T] {\n"
        "  return {first: p.second, second: p.first}\n"
        "}\n"
    )
    assert format_source(src) == src
