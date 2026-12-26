"""Every program in docs/guide/ runs, and prints what the page says it does.

The guide is the documentation the website publishes. A page that drifts from
the language is worse than no page, so each ```monty block is executed and any
```text block that follows it is compared against the real output.
"""

import io
import re
from contextlib import redirect_stdout
from pathlib import Path

import pytest

from monty import dist as D
from monty.display import render
from monty.errors import MontyError
from monty.interp import Interpreter

pytestmark = pytest.mark.skip(
    reason="the guide describes the Rust build, and crates/monty-cli/tests/guide.rs runs it"
)

GUIDE = Path(__file__).resolve().parent.parent / "docs" / "guide"
BLOCK = re.compile(r"```monty\n(.*?)```(?:\n+```text\n(.*?)```)?", re.DOTALL)
# A block the page shows to demonstrate a rejection. It must fail to check,
# and the message under it must be the one the checker really prints.
BAD = re.compile(r"```monty-error\n(.*?)```(?:\n+```text\n(.*?)```)?", re.DOTALL)


def blocks():
    for path in sorted(GUIDE.glob("*.md")):
        for index, match in enumerate(BLOCK.finditer(path.read_text()), 1):
            yield pytest.param(
                path.name, match.group(1), match.group(2), id=f"{path.stem}-{index}"
            )


def bad_blocks():
    for path in sorted(GUIDE.glob("*.md")):
        for index, match in enumerate(BAD.finditer(path.read_text()), 1):
            yield pytest.param(
                path.name, match.group(1), match.group(2), id=f"{path.stem}-bad-{index}"
            )


def run(code: str) -> str:
    """What a reader would see, printed output plus any trailing value."""
    D.set_seed(7)
    out = io.StringIO()
    with redirect_stdout(out):
        value = Interpreter(path=Path.cwd() / "-").run(code, autouse=True)
    printed = out.getvalue().rstrip("\n")
    if value is None:
        return printed
    return f"{printed}\n{render(value).text}" if printed else render(value).text


@pytest.mark.parametrize("name,code,expected", list(blocks()))
def test_guide_example(name, code, expected):
    try:
        got = run(code)
    except MontyError as error:
        pytest.fail(f"{name}: the example does not run\n{error.render()}")
    if expected is not None:
        assert got.strip() == expected.strip(), f"{name}: output does not match the page"


@pytest.mark.parametrize("name,code,expected", list(bad_blocks()))
def test_guide_rejection(name, code, expected):
    """A page that shows an error must show the error the checker gives."""
    with pytest.raises(MontyError) as caught:
        run(code)
    if expected is not None:
        assert caught.value.render().strip() == expected.strip(), (
            f"{name}: the page quotes a different message"
        )
