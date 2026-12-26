"""The examples must keep working. The ones that need no model run here;
the rest are checked, which is what catches syntax that has moved on."""

from pathlib import Path

import pytest
from conftest import golden

from monty.check import Checker
from monty.parser import parse

# These provide a model through a service, which only the Rust build has.
RUST_ONLY = {"street.mt", "tour.mt"}
EXAMPLES = [
    p
    for p in sorted(Path("examples").rglob("*.mt")) + sorted(Path("web").rglob("*.mt"))
    if p.name not in RUST_ONLY
]
OUTPUT = Path(__file__).parent / "golden" / "examples"
# These need something built, downloaded or reachable first, so they are
# checked but not run: a model for the media ones, `just rust-demo` for the
# Rust one, the network for the web one.
NEEDS_SETUP = {"meeting.mt", "ffi_rust.mt", "fetch.mt"}


@pytest.mark.parametrize("path", EXAMPLES, ids=lambda p: p.name)
def test_every_example_checks(path):
    result = Checker(path=path).check_program(parse(path.read_text()))
    assert [f"{d.line}: {d.message}" for d in result.diags] == []


@pytest.mark.parametrize(
    "path",
    [p for p in EXAMPLES if p.name not in NEEDS_SETUP],
    ids=lambda p: p.name,
)
def test_model_free_examples_run(path, transcript):
    golden(path, transcript(path), OUTPUT / f"{path.stem}.out")


def test_run_commands_name_the_right_file():
    # The extension changed from .monty to .mt; a stale comment tells a
    # reader to run a file that is not there.
    for path in EXAMPLES:
        assert ".monty" not in path.read_text(), path
