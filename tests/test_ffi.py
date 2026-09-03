"""The C boundary, run rather than checked.

Everything here calls libc for real, because marshalling is the part that
static checking cannot see.
"""

import ctypes

import pytest

from monty import ffi
from monty.errors import MontyError
from monty.ffi import Cell, Pointer
from monty.interp import Interpreter
from monty.values import MISSING

# strtol writes the address of the first unparsed character through its
# second argument, which makes it the smallest real out parameter in libc.
STRTOL = 'foreign "c" {\n  fn strtol(text: cstr, rest: out, base: i32) -> i64\n}\n'


def run(source: str):
    return Interpreter().run(source)


def test_c_writes_through_an_out_parameter():
    result = run(
        STRTOL
        + "let rest = cell()\n"
        + 'let n = strtol("42abc", rest, 10)\n'
        + "(n, is_null(cell_ptr(rest)))\n"
    )
    assert result == (42.0, False)


def test_a_fresh_cell_holds_no_string_and_no_address():
    assert run("cell_str(cell())\n") is MISSING
    assert run("is_null(cell_ptr(cell()))\n") is True


def test_a_cell_reads_back_the_string_it_points_at():
    # Written here rather than left over from strtol, because the buffer a
    # cstr argument is marshalled into does not outlive the call.
    buffer = ctypes.create_string_buffer(b"abc")
    box = Cell()
    box.box = ctypes.cast(buffer, ctypes.c_void_p)
    assert ffi.cell_str(box) == "abc"


def test_an_out_parameter_takes_nothing_but_a_cell():
    with pytest.raises(MontyError, match="wants cell"):
        run(STRTOL + 'let n = strtol("42", ptr_of(0), 10)\n')
    with pytest.raises(MontyError, match="wants a cell to write through"):
        ffi._argument("out", Pointer(0), "strtol", 2, None)


def test_ptr_of_names_an_address_and_null_is_zero():
    assert run("is_null(ptr_of(0))\n") is True
    assert run("is_null(ptr_of(0 - 1))\n") is False
    assert run("is_null(null())\n") is True
    with pytest.raises(MontyError, match="ptr_of wants a number"):
        ffi.ptr_of("nope")


def test_a_cell_and_a_pointer_present_themselves():
    assert Cell().monty_repr() == "<cell 0x0>"
    assert Pointer(0).monty_repr() == "<ptr null>"
    assert Pointer(255).monty_repr() == "<ptr 0xff>"
