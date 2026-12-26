"""The test blocks written in monty, run by pytest.

`monty test` finds them and passes. Nothing made `just test` run them, so
the language's own suite and the interpreter's suite could drift apart
without either going red.
"""

import re
from pathlib import Path

import pytest

from monty.analysis import project_files as _project_files
from monty.mttest import run_tests as _run_tests

# The word "test" appears in the prose of files that declare none, so the
# opening of a block is what selects a file.
DECLARES_A_TEST = re.compile(r'^[ \t]*test "', re.MULTILINE)
# Services, derives and `**` exist only in the Rust build, which tests these
# files itself.
RUST_ONLY = [Path("crates"), Path("demos"), Path("www"), Path("tests/operators.mt")]
FILES = [
    p
    for p in _project_files()
    if not any(p.is_relative_to(r) for r in RUST_ONLY) and DECLARES_A_TEST.search(p.read_text())
]
# Its foreign block points at a shared library that `just rust-demo` builds.
NEEDS_BUILD = {"ffi_rust.mt": Path("examples/rust/target/release")}


@pytest.mark.parametrize("path", FILES, ids=str)
def test_monty_test_blocks_pass(path):
    needs = NEEDS_BUILD.get(path.name)
    if needs is not None and not list(needs.glob("libmontydemo.*")):
        pytest.skip(f"{needs} is empty, run `just rust-demo`")
    passed, failures = _run_tests(path, None)
    assert [f"{display}: {message}" for display, message, _ in failures] == []
    assert passed or not failures, f"{path} declared tests but ran none"


def test_the_whole_monty_suite_is_accounted_for():
    """A file that stops being discovered is a silent loss of coverage."""
    total = 0
    for path in FILES:
        if path.name in NEEDS_BUILD:
            continue
        passed, _ = _run_tests(path, None)
        total += len(passed)
    assert total >= 60, f"only {total} monty tests ran"
