import os
import pathlib

import pytest

from monty import dist as D
from monty.cache import Cache
from monty.check import Checker
from monty.interp import Interpreter
from monty.parser import parse
from monty.runtime import Runtime, set_runtime


@pytest.fixture(autouse=True)
def fresh_runtime(monkeypatch):
    monkeypatch.setenv("MONTY_FAKE", "1")
    cache = Cache(":memory:")
    set_runtime(Runtime(cache=cache))
    D.set_seed(7)
    yield
    set_runtime(None)
    cache.close()


@pytest.fixture
def run():
    interp = Interpreter()
    return interp.run


@pytest.fixture
def transcript(capsys):
    """What `monty run <path>` puts on a terminal, as one string.

    Asserting on a value a function returned cannot catch a change in how
    that value is presented, in what order a program prints, or in how an
    error reads. This can, so the golden files compare it byte for byte.
    """

    def of(path: pathlib.Path) -> str:
        from monty.display import render
        from monty.errors import MontyError

        capsys.readouterr()
        try:
            result = Interpreter(path=path).run(path.read_text())
            if result is not None:
                print(render(result).text)
        except MontyError as error:
            print(error.render())
        return capsys.readouterr().out

    return of


def golden(path: pathlib.Path, got: str, expected: pathlib.Path):
    """Compare against the recorded output, or rewrite it under
    MONTY_GOLDEN=regen so a deliberate change arrives as a diff."""
    if os.environ.get("MONTY_GOLDEN") == "regen":
        expected.parent.mkdir(parents=True, exist_ok=True)
        expected.write_text(got)
        return
    assert expected.exists(), f"no {expected.name}, run MONTY_GOLDEN=regen"
    assert got == expected.read_text(), f"{path} no longer prints what it did"


def diags(src: str):
    """Everything the checker says about a program."""
    return Checker().check_program(parse(src)).diags


def errors(src: str) -> list[str]:
    return [d.message for d in diags(src)]


def ok(src: str):
    assert errors(src) == []


def write(tmp_path, name: str, source: str):
    path = tmp_path / name
    path.write_text(source)
    return path


def run_main(project, source: str):
    """Run `source` as the main file of a project, so `use` resolves
    against that project's packages/ directory."""
    main = project / "main.mt"
    main.write_text(source)
    return Interpreter(path=main).run(source)


def errors_in(project, source: str) -> list[str]:
    main = project / "main.mt"
    main.write_text(source)
    return [d.message for d in Checker(path=main).check_program(parse(source)).diags]


# Every test file is one area of the language. The name is the marker,
# so `pytest -m schemas` runs that area, and the summary at the end of a
# run says which areas are working.

AREAS = [
    ("golden", "test_golden", "golden output"),
    ("lexer", "test_lexer", "lexer"),
    ("parser", "test_parser", "parser refusals"),
    ("roundtrip", "test_roundtrip", "parser and formatter"),
    ("mtsuite", "test_mtsuite", "test blocks in .mt files"),
    ("lang", "test_lang", "language core"),
    ("interp", "test_interp", "interpreter"),
    ("check", "test_check", "checker"),
    ("types", "test_types", "type algebra"),
    ("validate", "test_validate", "marshalling engine"),
    ("signatures", "test_signatures", "builtin signatures"),
    ("dist", "test_dist", "distributions"),
    ("match", "test_match", "pattern matching"),
    ("doc", "test_doc", "doc comments"),
    ("guide", "test_guide", "the guide"),
    ("sys", "test_sys", "the sys package"),
    ("web", "test_web", "the web package"),
    ("session", "test_session", "agent sessions"),
    ("cache", "test_cache", "the model cache"),
    ("openai_compat", "test_openai_compat", "openai-compatible provider"),
    ("remote_provider", "test_remote_provider", "remote provider"),
    ("media", "test_media", "media"),
    ("pixels", "test_pixels", "pixels and colours"),
    ("tables", "test_tables", "tables and columns"),
    ("units", "test_units", "numbers with units"),
    ("robot", "test_robot", "the robot package"),
    ("openpi", "test_openpi", "the openpi client"),
    ("schemas", "test_schemas", "schemas and marshalling"),
    ("generics", "test_generics", "generics"),
    ("params", "test_params", "arguments and destructuring"),
    ("fstrings", "test_fstrings", "strings and functions"),
    ("streams", "test_streams", "streams and generators"),
    ("format", "test_format", "formatter"),
    ("mttest", "test_mttest", "monty test"),
    ("modules", "test_modules", "modules"),
    ("native", "test_native", "native packages"),
    ("cells", "test_cells", "notebook cells"),
    ("notebook", "test_notebook", "notebook"),
    ("kernel", "test_kernel", "kernel"),
    ("display", "test_display", "presentation"),
    ("examples", "test_examples", "examples"),
    ("cli", "test_cli", "cli"),
    ("repl", "test_repl", "the repl"),
    ("lsp", "test_lsp", "language server"),
    ("mentat", "test_mentat", "mentat"),
    ("packaging", "test_packaging", "packaging"),
]

_MARKER_FOR_MODULE = {module: marker for marker, module, _ in AREAS}
_LABEL_FOR_MARKER = {marker: label for marker, _, label in AREAS}
_ORDER = {marker: i for i, (marker, _, _) in enumerate(AREAS)}
_TALLIES: dict = {}


def _area_of(stem: str) -> str | None:
    """A file's area marker. Files outside AREAS still get one, derived
    from the name, so a new test file is never silently untallied."""
    if stem in _MARKER_FOR_MODULE:
        return _MARKER_FOR_MODULE[stem]
    if stem.startswith("test_"):
        return stem[len("test_"):]
    return None


def pytest_configure(config):
    for marker, _, label in AREAS:
        config.addinivalue_line("markers", f"{marker}: {label}")


def pytest_collection_modifyitems(config, items):
    """Tag every test with its area, derived from the file it lives in."""
    for item in items:
        marker = _area_of(item.path.stem)
        if marker is None:
            continue
        if marker not in _LABEL_FOR_MARKER:
            config.addinivalue_line("markers", f"{marker}: {marker}")
        item.add_marker(getattr(pytest.mark, marker))


def pytest_runtest_logreport(report):
    if report.when != "call" and not (report.when == "setup" and report.skipped):
        return
    marker = _area_of(pathlib.Path(report.fspath).stem)
    if marker is None:
        return
    tally = _TALLIES.setdefault(marker, {"passed": 0, "failed": 0, "skipped": 0})
    if report.passed and report.when == "call":
        tally["passed"] += 1
    elif report.failed:
        tally["failed"] += 1
    elif report.skipped:
        tally["skipped"] += 1


def pytest_terminal_summary(terminalreporter):
    if not _TALLIES:
        return
    labels = [_LABEL_FOR_MARKER.get(m, m) for m in _TALLIES]
    width = max(len(label) for label in labels)
    terminalreporter.write_line("")
    for marker in sorted(_TALLIES, key=lambda m: _ORDER.get(m, 99)):
        tally = _TALLIES[marker]
        label = _LABEL_FOR_MARKER.get(marker, marker)
        counts = f"{tally['passed']:3d}"
        if tally["skipped"]:
            counts += f"  {tally['skipped']} skipped"
        if tally["failed"]:
            terminalreporter.write_line(
                f"  {label:<{width}}  {counts}  {tally['failed']} FAILED", red=True
            )
        else:
            terminalreporter.write_line(f"  {label:<{width}}  {counts}", green=True)
    _TALLIES.clear()
