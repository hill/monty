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
        'use "./packages/handles"\n'
        'fn name(h: handles.Handle) -> str {\n  return handles.label(h)\n}\n'
        'name(handles.make("a"))'
    )
    assert run_main(package, src) == "a"


def test_an_opaque_type_has_no_structure(package):
    msgs = errors_in(
        package, 'use "./packages/handles"\nhandles.make("a").label'
    )
    assert "has no field" in msgs[0]


def test_an_opaque_type_does_not_accept_other_values(package):
    msgs = errors_in(package, 'use "./packages/handles"\nhandles.label("plain")')
    assert "argument wants Handle" in msgs[0]


# the Python half


def test_native_functions_reach_their_implementation(package):
    assert run_main(package, 'use "./packages/handles"\nhandles.label(handles.make("x"))') == "x"


def test_a_native_can_call_back_into_monty(package):
    src = (
        'use "./packages/handles"\n'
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
        run_main(package, 'use "./packages/handles"\nhandles.absent()')


def test_a_declaration_without_a_python_half_is_an_error(tmp_path):
    (tmp_path / "solo.mt").write_text("native fn nope() -> num\n")
    with pytest.raises(MontyError, match="no implementation"):
        run_main(tmp_path, 'use "./solo"\nsolo.nope()')


def test_a_broken_python_half_names_the_file(package):
    (package / "packages" / "handles" / "native.py").write_text("raise ValueError('boom')\n")
    with pytest.raises(MontyError, match="native.py failed to load"):
        run_main(package, 'use "./packages/handles"\nhandles.make("x")')


# the guarantee that makes linting safe


def test_checking_never_imports_the_python_half(package):
    (package / "packages" / "handles" / "native.py").write_text(
        "raise ValueError('this import must never happen')\n"
    )
    # The Python half is broken, yet checking succeeds: it reads only the
    # declarations. This is what keeps `monty lint` and the LSP safe.
    assert errors_in(package, 'use "./packages/handles"\nhandles.make("x")') == []


# Foreign declarations: named parameters, structs and callbacks.


def foreign_errors(source: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(source)).diags]


LIBC = 'foreign "c" {\n  fn strlen(text: cstr) -> i64\n}\n'


def test_named_foreign_parameters_parse_and_check():
    stmts = parse(LIBC)
    assert stmts[0].decls[0].params == [("text", "cstr")]
    assert foreign_errors(LIBC + 'let n = strlen(text: "abc")') == []


def test_a_foreign_parameter_may_stay_unnamed():
    src = 'foreign "c" {\n  fn strlen(cstr) -> i64\n}\nlet n = strlen("abc")'
    assert foreign_errors(src) == []


def test_an_unknown_named_foreign_argument_is_refused():
    assert "no parameter 'nope'" in foreign_errors(LIBC + 'let n = strlen(nope: "a")')[0]


def test_a_struct_declares_a_record_type():
    src = (
        'foreign "c" {\n'
        "  struct Point { x: f64, y: f64 }\n"
        "  fn nothing(p: Point) -> f64\n"
        "}\n"
        "fn use_it(p: Point) -> num {\n  return p.x\n}"
    )
    assert foreign_errors(src) == []


def test_a_struct_argument_must_have_every_field():
    src = (
        'foreign "c" {\n'
        "  struct Point { x: f64, y: f64 }\n"
        "  fn nothing(p: Point) -> f64\n"
        "}\n"
        "let d = nothing({x: 1})"
    )
    assert "wants Point" in foreign_errors(src)[0]


CALLBACK = (
    'foreign "c" {\n'
    "  fn takes(f: fn(i32) -> i32, n: i32) -> i32\n"
    "}\n"
)


def test_a_callback_parameter_types_as_a_monty_function():
    src = CALLBACK + "let r = takes(fn(n: num) -> num {\n  return n\n}, 1)"
    assert foreign_errors(src) == []


def test_a_callback_with_the_wrong_shape_is_refused():
    src = CALLBACK + 'let r = takes(fn(s: str) -> str {\n  return s\n}, 1)'
    assert "wants fn(num) -> num" in foreign_errors(src)[0]


def test_a_non_function_where_a_callback_belongs_is_refused():
    assert "wants fn(num) -> num" in foreign_errors(CALLBACK + "let r = takes(5, 1)")[0]


def test_a_callback_cannot_return_a_string():
    # The bytes would have to outlive the call and nobody owns them.
    src = 'foreign "c" {\n  fn takes(f: fn(i32) -> cstr) -> i32\n}'
    assert "cannot return 'cstr'" in foreign_errors(src)[0]


def test_a_callback_cannot_take_a_callback():
    src = 'foreign "c" {\n  fn takes(f: fn(fn(i32) -> i32) -> i32) -> i32\n}'
    assert "plain C values" in foreign_errors(src)[0]


def test_foreign_declarations_format():
    from monty.format import format_source

    src = (
        'foreign "sqlite3" {\n'
        "  struct Point {x: f64, y: f64}\n"
        "  fn plain(ptr, i32) -> i64\n"
        "  fn named(db: ptr, index: i32) -> i64\n"
        "  fn callback(f: fn(i32) -> i32, n: i32) -> i32\n"
        "  fn shaped(a: Point) -> Point\n"
        "  fn nothing(p: ptr)\n"
        "}\n"
    )
    assert format_source(src) == src
