"""One file's findings, in one shape.

`monty lint`, the language server and the Mentat all report what the checker
found, and each has its own wire format. What they must not each invent is
the finding itself, or a hole is an error in one tool and invisible in the
next. A hole is reported here with its own severity, and every caller
decides what to do with it.
"""

from dataclasses import dataclass
from pathlib import Path

from .check import Checker
from .errors import MontyError
from .modules import Loader
from .parser import parse

HOLE_MESSAGE = "typed hole remains in the program"
HOLE_HINT = "ask `monty mentat` what fits here"


@dataclass(frozen=True)
class Diag:
    """One finding. `end` is the column after the last one it covers, and
    None means the finding has no span and reads over the whole line."""

    line: int
    col: int
    message: str
    hint: str | None = None
    severity: str = "error"  # "error" for a checker diagnostic, "hint" for a hole
    end: int | None = None


def project_files() -> list[Path]:
    """Every monty file a whole-project command should look at."""
    ignored = {"build", "dist", "node_modules", "__pycache__"}
    return sorted(
        path
        for path in Path(".").rglob("*.mt")
        if not any(part.startswith(".") or part in ignored for part in path.parts)
    )


def of_result(result) -> list[Diag]:
    """The findings in a CheckResult, for a caller which has already checked."""
    found = [Diag(d.line, d.col, d.message, d.hint, "error", d.end) for d in result.diags]
    # A hole is written `?`, one character wide.
    found += [
        Diag(hole.node.line, hole.node.col, HOLE_MESSAGE, HOLE_HINT, "hint", hole.node.col + 1)
        for hole in result.holes
    ]
    return found


def check(
    source: str, path: str | Path = "main.mt", loader: Loader | None = None
) -> tuple[list[Diag], object | None]:
    """(the findings, the checker's result). The result is None for a file
    that will not parse, and such a file has exactly one finding, because
    nothing after the first parse error is known."""
    path = Path(path)
    try:
        program = parse(source)
    except MontyError as error:
        return [Diag(error.line or 0, 0, error.message, error.hint)], None
    result = Checker(path=path, loader=loader or Loader({path: source})).check_program(program)
    return of_result(result), result


def diagnostics(
    source: str, path: str | Path = "main.mt", loader: Loader | None = None
) -> list[Diag]:
    return check(source, path, loader)[0]
