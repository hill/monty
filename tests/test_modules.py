"""The module system: use, namespaces, packages as directories, and the
check/load split that keeps linting free of side effects."""

import pytest
from conftest import errors_in, run_main, write

from monty.errors import MontyError
from monty.format import format_source
from monty.interp import Interpreter
from monty.modules import Loader, default_alias
from monty.parser import parse

PACKAGE = """\
## A point in the plane.
type Point = {x: num, y: num}

fn add(a: num, b: num) -> num {
  return a + b
}

fn head[T](xs: T[]) -> T {
  return xs[0]
}

fn _hidden(n: num) -> num {
  return n
}
"""


@pytest.fixture
def project(tmp_path):
    """A tmp project with a mathx package and a place to put a main file."""
    package = tmp_path / "packages" / "mathx"
    package.mkdir(parents=True)
    (package / "mathx.mt").write_text(PACKAGE)
    return tmp_path


# namespaces


def test_default_alias_is_the_last_segment():
    assert default_alias("packages/sqlite") == "sqlite"
    assert default_alias("other/thing.mt") == "thing"
    assert default_alias("my-pkg") == "my_pkg"


def test_values_come_through_the_namespace(project):
    assert run_main(project, 'use "./packages/mathx"\nmathx.add(2, 3)') == 5.0


def test_explicit_alias(project):
    assert run_main(project, 'use "./packages/mathx" as m\nm.add(1, 1)') == 2.0


def test_types_come_through_the_namespace(project):
    src = (
        'use "./packages/mathx"\n'
        "fn origin() -> mathx.Point {\n  return {x: 0, y: 0}\n}\n"
        "origin()"
    )
    assert run_main(project, src) == {"x": 0.0, "y": 0.0}


def test_generics_instantiate_through_a_namespace(project):
    # Each use gets a fresh instantiation, the same as a bare name would.
    src = (
        'use "./packages/mathx"\n'
        "let a: num = mathx.head([7, 8])\n"
        'let b: str = mathx.head(["x"])\n'
        "a"
    )
    assert run_main(project, src) == 7.0


def test_underscore_names_are_private(project):
    assert "has no method '_hidden'" in errors_in(
        project, 'use "./packages/mathx"\nmathx._hidden(1)'
    )[0]


def test_a_module_cannot_be_assigned_into(project):
    msgs = errors_in(project, 'use "./packages/mathx"\nmathx.add = 1')
    assert "cannot assign into the module 'mathx'" in msgs[0]


def test_module_names_appear_in_diagnostics(project):
    # Not the whole expanded record.
    assert "mathx has no method" in errors_in(
        project, 'use "./packages/mathx"\nmathx.nope()'
    )[0]


# packages as directories


def test_a_package_is_a_directory_of_files(project):
    (project / "packages" / "mathx" / "extra.mt").write_text(
        "fn triple(n: num) -> num {\n  return n * 3\n}\n"
    )
    assert run_main(project, 'use "./packages/mathx"\nmathx.triple(2)') == 6.0


def test_package_files_may_refer_to_later_files(project):
    package = project / "packages" / "forward"
    package.mkdir()
    (package / "a.mt").write_text("fn answer() -> num { return value() }\n")
    (package / "z.mt").write_text("fn value() -> num { return 42 }\n")
    assert run_main(project, 'use "./packages/forward"\nforward.answer()') == 42.0


def test_a_package_resolves_relative_imports_from_its_directory(project):
    package = project / "packages" / "nested"
    package.mkdir()
    (package / "nested.mt").write_text(
        'use "./_helper"\nfn answer() -> num { return _helper.value() }\n'
    )
    (package / "_helper.mt").write_text("fn value() -> num { return 42 }\n")
    assert run_main(project, 'use "./packages/nested"\nnested.answer()') == 42.0


def test_a_single_file_is_also_a_module(project):
    (project / "solo.mt").write_text("fn one() -> num {\n  return 1\n}\n")
    assert run_main(project, 'use "./solo"\nsolo.one()') == 1.0


def test_paths_resolve_against_the_importing_file(project):
    nested = project / "deep"
    nested.mkdir()
    (nested / "helper.mt").write_text("fn two() -> num {\n  return 2\n}\n")
    # `use "helper"` inside deep/ resolves to deep/helper.mt, not cwd.
    (nested / "user.mt").write_text('use "./helper"\nfn four() -> num {\n  return helper.two() * 2\n}\n')
    assert run_main(project, 'use "./deep/user"\nuser.four()') == 4.0


def test_a_missing_module_says_where_it_looked(project):
    with pytest.raises(MontyError, match="no module at './nope'"):
        run_main(project, 'use "./nope"')


def test_a_missing_package_lists_the_search_path(project):
    with pytest.raises(MontyError, match="no package named 'nope'"):
        run_main(project, 'use "nope"')


# cycles and caching


def test_import_cycles_are_reported_once(project):
    (project / "a.mt").write_text('use "./b"\nfn f() -> num {\n  return 1\n}\n')
    (project / "b.mt").write_text('use "./a"\nfn g() -> num {\n  return 2\n}\n')
    msgs = errors_in(project, 'use "./a"')
    assert msgs[0] == "import cycle: a.mt -> b.mt -> a.mt"


def test_a_module_is_checked_once(project):
    loader = Loader()
    first = loader.check("./packages/mathx", project / "main.mt")
    second = loader.check("./packages/mathx", project / "main.mt")
    assert first is second


def test_a_module_top_level_runs_once(project, capsys):
    (project / "noisy.mt").write_text('print("loaded")\nfn f() -> num {\n  return 1\n}\n')
    (project / "mid.mt").write_text('use "./noisy"\nfn g() -> num {\n  return noisy.f()\n}\n')
    main = project / "main.mt"
    src = 'use "./noisy"\nuse "./mid"\nnoisy.f() + mid.g()'
    main.write_text(src)
    assert Interpreter(path=main).run(src) == 2.0
    assert capsys.readouterr().out.count("loaded") == 1


# the search path


def test_a_bare_spec_is_found_in_monty_packages(project):
    installed = project / "monty_packages" / "mathx"
    installed.mkdir(parents=True)
    (installed / "mathx.mt").write_text(PACKAGE)
    # No ./ prefix, so this is a package, not a path.
    assert run_main(project, 'use "mathx"\nmathx.add(2, 2)') == 4.0


def test_monty_packages_is_found_by_walking_up(project):
    installed = project / "monty_packages" / "mathx"
    installed.mkdir(parents=True)
    (installed / "mathx.mt").write_text(PACKAGE)
    deep = project / "a" / "b"
    deep.mkdir(parents=True)
    main = deep / "main.mt"
    src = 'use "mathx"\nmathx.add(1, 1)'
    main.write_text(src)
    assert Interpreter(path=main).run(src) == 2.0


def test_monty_path_overrides(project, monkeypatch):
    elsewhere = project / "vendor" / "mathx"
    elsewhere.mkdir(parents=True)
    (elsewhere / "mathx.mt").write_text(PACKAGE.replace("return a + b", "return a * b"))
    monkeypatch.setenv("MONTY_PATH", str(project / "vendor"))
    assert run_main(project, 'use "mathx"\nmathx.add(3, 4)') == 12.0


# the check/load split


def test_checking_never_runs_user_code(project, capsys):
    (project / "noisy.mt").write_text('print("SIDE EFFECT")\nfn f() -> num {\n  return 1\n}\n')
    assert errors_in(project, 'use "./noisy"\nnoisy.f()') == []
    assert "SIDE EFFECT" not in capsys.readouterr().out


# placement and formatting


def test_use_must_be_top_level():
    with pytest.raises(MontyError, match="top level"):
        parse('fn f() {\n  use "x"\n}')


def test_use_wants_a_quoted_path():
    with pytest.raises(MontyError, match="a plain path"):
        parse("use nope")


def test_use_formats():
    src = 'use "packages/sqlite"\nuse "other/thing" as t\n'
    assert format_source(src) == src


def test_a_redundant_alias_is_dropped_by_the_formatter():
    assert format_source('use "packages/sqlite" as sqlite\n') == 'use "packages/sqlite"\n'


# calling a function held in a record field, which is what a namespace does


def test_record_fields_holding_functions_are_callable(run):
    src = (
        "fn double(n: num) -> num {\n  return n * 2\n}\n"
        "let ops = {double: double}\n"
        "ops.double(4)"
    )
    assert run(src) == 8.0


def test_a_package_converts_with_its_own_types(tmp_path):
    """The caller has a type of the same name, and it is the wrong one."""
    write(tmp_path, "shop.mt", "type Row = {a: num}\nfn load(j: Json) -> Row {\n  return j as Row\n}\n")
    source = 'use "./shop"\ntype Row = {b: str}\nshop.load(json_text("{\\"a\\": 1}"))'
    assert run_main(tmp_path, source) == {"a": 1}
