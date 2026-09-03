"""The declared signatures and the code that implements them agree.

signatures.py says what every built-in method takes and returns. These
tests call each one for real and compare, so a handler cannot quietly
drift away from the line that documents it.
"""

import pytest

from monty.check import (
    LIST_METHODS,
    MAP_METHODS,
    MEDIA_METHODS,
    SET_METHODS,
    STR_METHODS,
    STREAM_METHODS,
    Checker,
)
from monty.interp import LIST_METHODS as RUNTIME_LIST
from monty.interp import STRING_METHODS as RUNTIME_STR
from monty.parser import parse
from monty.signatures import (
    SIGNATURES,
    TApp,
    TFn,
    TList,
    TName,
    TOpt,
    TRecord,
    TVar,
    by_name,
    render,
)
from monty.types import pretty_type

# How to make a value of each receiver, and what its element variable is.
# Every one of these types without running, so a media method needs no
# file and no model behind it.
RECEIVERS = {
    "T[]": ("[1, 2]", {"T": TName("num")}),
    "num[]": ("[1, 2]", {"T": TName("num")}),
    "str[]": ('["a", "b"]', {"T": TName("str")}),
    "T?[]": ("[1, 2].map(fn(n: num) -> num? => n)", {"T": TName("num")}),
    "U[][]": ("[[1], [2]]", {"U": TName("num")}),
    "str": ('"abc"', {}),
    "Stream[T]": ("_stream()", {"T": TName("num")}),
    "Map[K, V]": ("_map()", {"K": TName("str"), "V": TName("num")}),
    "Set[T]": ("_set()", {"T": TName("num")}),
    "Image": ('image("a")', {}),
    "Audio": ('audio("a")', {}),
    "Video": ('video("a")', {}),
    "Transcript": ('audio("a").text()', {}),
    "Socket": ('connect("h", 1)', {}),
}

PRELUDE = (
    "fn _stream() -> Stream[num] {\n  yield 1\n}\n"
    "fn _map() -> Map[str, num] {\n  return Map()\n}\n"
    "fn _set() -> Set[num] {\n  return Set()\n}\n"
)

# Free variables the receiver does not bind. A call has to pick something,
# and the choice only has to be a type the checker can tell apart.
FREE = {"U": TName("str"), "K": TName("num")}

# `ask` states less than the handler works out, because a record argument
# turns the answer into that record. Its result is checked by hand in
# test_check.py rather than here.
LOOSE_RETURN = {
    ("Image", "ask"): "a record argument makes the answer that record",
    ("Audio", "ask"): "a record argument makes the answer that record",
    ("Video", "ask"): "a record argument makes the answer that record",
}


def bind(t, binding):
    """Replace the type variables in a declared type with the call's own."""
    if isinstance(t, TVar):
        return binding.get(t.name, FREE.get(t.name, TName("num")))
    if isinstance(t, TList):
        return TList(bind(t.elem, binding))
    if isinstance(t, TOpt):
        return TOpt(bind(t.inner, binding))
    if isinstance(t, TFn):
        return TFn(tuple(bind(p, binding) for p in t.params), bind(t.ret, binding))
    if isinstance(t, TApp):
        return TApp(t.name, tuple(bind(a, binding) for a in t.args))
    if isinstance(t, TRecord):
        return TRecord(tuple((n, bind(f, binding)) for n, f in t.fields))
    return t


def sample(t, binding) -> str:
    """A monty expression of a declared type."""
    t = bind(t, binding)
    if isinstance(t, TList):
        return f"[{sample(t.elem, binding)}]"
    if isinstance(t, TOpt):
        return sample(t.inner, binding)
    if isinstance(t, TFn):
        params = ", ".join(f"p{i}: {render(p)}" for i, p in enumerate(t.params))
        return f"fn({params}) => {sample(t.ret, binding)}"
    literal = {"num": "1", "str": '"a"', "bool": "true", "dur": "1s"}.get(t.name)
    if literal is None:
        raise AssertionError(f"no sample value for {render(t)}")
    return literal


# Arguments the table cannot generate. `chunk` wants a size or a `by` and
# exactly one of the two, which constrains the pair rather than either
# parameter, so the notation leaves both optional and the handler says the
# rest. A call built from the required parameters alone would be no call.
SPECIAL_ARGS = {("T[]", "chunk"): "1"}


def call_source(sig) -> str:
    """A call to one method, with every required argument supplied."""
    receiver, binding = RECEIVERS[sig.recv]
    override = SPECIAL_ARGS.get((sig.key, sig.name))
    if override is not None:
        return f"{PRELUDE}let _out = {receiver}.{sig.name}({override})", binding
    positional, named = [], []
    for p in sig.params:
        if p.optional:
            continue
        text = sample(p.type, binding)
        (named if p.named_only else positional).append(
            f"{p.name}: {text}" if p.named_only else text
        )
    args = ", ".join(positional + named)
    return f"{PRELUDE}let _out = {receiver}.{sig.name}({args})", binding


def infer(src: str, name: str = "_out") -> str:
    checker = Checker()
    result = checker.check_program(parse(src))
    assert result.diags == [], [d.message for d in result.diags]
    return pretty_type(checker.module[name].type)


def checker_tables() -> set:
    """Every (receiver, name) the checker dispatches on."""
    pairs = {("T[]", name) for name in LIST_METHODS}
    pairs |= {("str", name) for name in STR_METHODS}
    pairs |= {("Stream[T]", name) for name in STREAM_METHODS}
    pairs |= {("Map[K, V]", name) for name in MAP_METHODS}
    pairs |= {("Set[T]", name) for name in SET_METHODS}
    pairs |= {(t.name, name) for t, name in MEDIA_METHODS}
    return pairs


def test_every_checker_method_is_declared():
    assert checker_tables() - set(SIGNATURES) == set()


def test_every_declaration_has_a_checker_handler():
    assert set(SIGNATURES) - checker_tables() == set()


def test_every_runtime_method_is_declared():
    assert {("str", name) for name in RUNTIME_STR} <= set(SIGNATURES)
    assert {("T[]", name) for name in RUNTIME_LIST} <= set(SIGNATURES)


def test_the_runtime_and_the_checker_offer_the_same_list_methods():
    assert set(RUNTIME_LIST) == set(LIST_METHODS)
    assert set(RUNTIME_STR) == set(STR_METHODS)


@pytest.mark.parametrize("key", sorted(SIGNATURES), ids=lambda k: f"{k[0]}.{k[1]}")
def test_a_call_matches_its_declared_return_type(key):
    sig = SIGNATURES[key]
    src, binding = call_source(sig)
    found = infer(src)
    if key in LOOSE_RETURN:
        pytest.skip(LOOSE_RETURN[key])
    assert found == render(bind(sig.ret, binding))


@pytest.mark.parametrize("key", sorted(SIGNATURES), ids=lambda k: f"{k[0]}.{k[1]}")
def test_one_argument_too_many_is_refused(key):
    sig = SIGNATURES[key]
    src, _ = call_source(sig)
    too_many = src.replace(f".{sig.name}(", f".{sig.name}(1, ", 1)
    assert Checker().check_program(parse(too_many)).diags != []


def test_every_declaration_carries_a_doc_line():
    assert [key for key, sig in SIGNATURES.items() if not sig.doc] == []


def test_a_name_with_several_meanings_keeps_all_of_them():
    assert {sig.recv for sig in by_name("count")} == {"T[]", "str", "Image"}
    assert {sig.recv for sig in by_name("find")} == {
        "T[]", "Image", "Audio", "Video", "Transcript"
    }


def test_the_readme_names_every_method():
    """A method with no mention in the README is undocumented. Nothing here
    checks how well it is described, only that the name reached the page."""
    import pathlib
    import re

    readme = pathlib.Path(__file__).parent.parent / "README.md"
    text = readme.read_text()
    absent = {name for _, name in SIGNATURES if not re.search(rf"\b{re.escape(name)}\b", text)}
    assert absent == set()
