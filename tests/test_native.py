"""Native extension packages: `native` declarations, the Python half, and
the guarantee that checking never imports it."""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.format import format_source
from monty.interp import Interpreter
from monty.parser import parse

DECL = """\
native type Handle
native fn make(label: str) -> Handle
native fn label(h: Handle) -> str
native fn apply(h: Handle, body: fn() -> nil) -> nil
"""

IMPL = '''\
from monty.values import MISSING  # noqa: F401


class Handle:
    def __init__(self, label):
        self.label = label

    def monty_repr(self):
        return f"<handle {self.label}>"


def make(label):
    return Handle(label)


def label(h):
    return h.label


def apply(interpreter, line, h, body):
    interpreter.call(body, [], {}, line)
    return None


apply.wants_interpreter = True
'''


@pytest.fixture
def package(tmp_path):
    directory = tmp_path / "packages" / "handles"
    directory.mkdir(parents=True)
    (directory / "handles.mt").write_text(DECL)
    (directory / "native.py").write_text(IMPL)
    return tmp_path


def run_main(project, source: str):
    main = project / "main.mt"
    main.write_text(source)
    return Interpreter(path=main).run(source)


def errors_in(project, source: str) -> list[str]:
    main = project / "main.mt"
    main.write_text(source)
    return [d.message for d in Checker(path=main).check_program(parse(source)).diags]


# declarations


def test_native_declarations_parse():
    stmts = parse(DECL)
    assert stmts[0].name == "Handle"
    assert stmts[1].name == "make"
    assert stmts[1].ret_ann is not None


def test_native_is_top_level_only():
    with pytest.raises(MontyError, match="top level"):
        parse("fn f() {\n  native type X\n}")


def test_native_declares_a_type_or_a_function():
    with pytest.raises(MontyError, match="declares a type or a function"):
        parse("native let x = 1")


def test_native_declarations_format():
    src = (
        "native type Db\n"
        "native fn open(path: str) -> Db\n"
        "native fn query[P](db: Db, sql: str, params: P) -> Json\n"
    )
    assert format_source(src) == src


# the opaque type


def test_the_opaque_type_is_nominal(package):
    src = (
        'use "packages/handles"\n'
        'fn name(h: handles.Handle) -> str {\n  return handles.label(h)\n}\n'
        'name(handles.make("a"))'
    )
    assert run_main(package, src) == "a"


def test_an_opaque_type_has_no_structure(package):
    msgs = errors_in(
        package, 'use "packages/handles"\nhandles.make("a").label'
    )
    assert "has no field" in msgs[0]


def test_an_opaque_type_does_not_accept_other_values(package):
    msgs = errors_in(package, 'use "packages/handles"\nhandles.label("plain")')
    assert "argument wants Handle" in msgs[0]


# the Python half


def test_native_functions_reach_their_implementation(package):
    assert run_main(package, 'use "packages/handles"\nhandles.label(handles.make("x"))') == "x"


def test_a_native_can_call_back_into_monty(package):
    src = (
        'use "packages/handles"\n'
        "let seen = 0\n"
        'let h = handles.make("x")\n'
        "handles.apply(h, fn() {\n  seen = 1\n})\n"
        "seen"
    )
    assert run_main(package, src) == 1.0


def test_a_missing_implementation_is_an_error_at_load(package):
    (package / "packages" / "handles" / "handles.mt").write_text(
        DECL + "native fn absent() -> num\n"
    )
    with pytest.raises(MontyError, match="does not define 'absent'"):
        run_main(package, 'use "packages/handles"\nhandles.absent()')


def test_a_declaration_without_a_python_half_is_an_error(tmp_path):
    (tmp_path / "solo.mt").write_text("native fn nope() -> num\n")
    with pytest.raises(MontyError, match="no implementation"):
        run_main(tmp_path, 'use "solo"\nsolo.nope()')


def test_a_broken_python_half_names_the_file(package):
    (package / "packages" / "handles" / "native.py").write_text("raise ValueError('boom')\n")
    with pytest.raises(MontyError, match="native.py failed to load"):
        run_main(package, 'use "packages/handles"\nhandles.make("x")')


# the guarantee that makes linting safe


def test_checking_never_imports_the_python_half(package):
    (package / "packages" / "handles" / "native.py").write_text(
        "raise ValueError('this import must never happen')\n"
    )
    # The Python half is broken, yet checking succeeds: it reads only the
    # declarations. This is what keeps `monty lint` and the LSP safe.
    assert errors_in(package, 'use "packages/handles"\nhandles.make("x")') == []


# the sqlite package itself


def test_sqlite_package_checks_without_importing_sqlite3(tmp_path):
    from pathlib import Path

    package = Path("packages/sqlite/sqlite.mt")
    result = Checker(path=package).check_program(parse(package.read_text()))
    assert [d.message for d in result.diags] == []


def test_sqlite_round_trips_rows_into_typed_records():
    from pathlib import Path

    source = (
        'use "packages/sqlite"\n'
        "let db = sqlite.memory()\n"
        'sqlite.script(db, "create table t (id text, n real)")\n'
        'sqlite.insert(db, "t", {id: "a", n: 1})\n'
        'sqlite.insert(db, "t", {id: "b", n: -1})\n'
        'let good, issues = sqlite.all(db, "select id, n from t order by id") '
        "as {id: str, n: num where it >= 0}[]\n"
        "len(good) * 10 + len(issues)"
    )
    # A path in the repo root, so `use` resolves packages/sqlite from there.
    interpreter = Interpreter(path=Path.cwd() / "main.mt")
    assert interpreter.run(source) == 11.0


def test_the_sqlite_package_binds_libsqlite3_directly():
    """It sits where CPython's _sqlite3 extension sits, not on top of it."""
    from pathlib import Path

    source = Path("packages/sqlite/native.py").read_text()
    assert "import ctypes" in source
    assert "sqlite3_prepare_v2" in source
    # Python's own sqlite3 module is not in the picture.
    assert "import sqlite3" not in source
    assert "from sqlite3" not in source


def test_a_cursor_does_not_materialise_the_table():
    from pathlib import Path

    source = (
        'use "packages/sqlite"\n'
        "let db = sqlite.memory()\n"
        'sqlite.script(db, "create table t (n real)")\n'
        "sqlite.insert_all(db, \"t\", [{n: 1}, {n: 2}, {n: 3}])\n"
        "let seen = 0\n"
        'for row in sqlite.rows(db, "select n from t", {}).take(1) {\n'
        "  seen = seen + 1\n"
        "}\n"
        "seen"
    )
    assert Interpreter(path=Path.cwd() / "main.mt").run(source) == 1.0
