"""Calling C from monty.

A `foreign` block declares a shared library and the C functions monty
wants from it. The declaration is monty source, so the checker reads it
and nothing has to be imported to type-check a program that uses one.

This module is the only place that knows how a monty value becomes a C
argument and back. It is deliberately small: a package binds a library by
writing declarations, never by shipping code in whatever language monty
happens to be implemented in today.

The C types are only spelling for the marshalling. A `foreign fn`'s
monty-facing signature is ordinary monty — `i32` is a `num` going in and
coming out, `cstr` is a `str` going in and a `str?` coming back, and
`ptr` is an opaque handle.
"""

import ctypes
import ctypes.util

from . import types as T
from .errors import MontyError

# The C types a declaration may use, and the monty types they present as.
PARAM_TYPES = {
    "i32": T.NUM,
    "i64": T.NUM,
    "f64": T.NUM,
    "cstr": T.STR,
    "ptr": T.PTR,
    # An out parameter: C writes through it. Spelled apart from `ptr` so a
    # declaration says which of its arguments are results.
    "out": T.CELL,
}
RETURN_TYPES = {
    "i32": T.NUM,
    "i64": T.NUM,
    "f64": T.NUM,
    "cstr": T.OptT(T.STR),  # a C string may be null
    "ptr": T.PTR,
    "nil": T.NIL,
}

_CTYPES = {
    "i32": ctypes.c_int32,
    "i64": ctypes.c_int64,
    "f64": ctypes.c_double,
    "cstr": ctypes.c_char_p,
    "ptr": ctypes.c_void_p,
    "out": ctypes.c_void_p,
    "nil": None,
}

# Beyond this a monty num cannot hold every integer, so a C function that
# returns one would be quietly wrong.
SAFE_INTEGER = 2**53


class Pointer:
    """An address, opaque to monty. It has no fields and no arithmetic:
    the only things a program can do with one are pass it back to C and
    ask whether it is null."""

    __slots__ = ("address",)

    def __init__(self, address):
        self.address = address or 0

    def monty_repr(self) -> str:
        return "<ptr null>" if not self.address else f"<ptr 0x{self.address:x}>"


class Cell:
    """A pointer-sized slot, for a C function that writes through an out
    parameter. `sqlite3_open_v2` wants somewhere to put the handle it
    opens; this is that somewhere."""

    __slots__ = ("box",)

    def __init__(self):
        self.box = ctypes.c_void_p()

    def monty_repr(self) -> str:
        return f"<cell 0x{self.box.value or 0:x}>"


_LIBRARIES: dict[str, ctypes.CDLL] = {}


def library(name: str, base=None) -> ctypes.CDLL:
    """Load a shared library. A plain name is looked up the way a linker
    would; a path is resolved against the file that declared it, so a
    package can ship a library it built itself."""
    from pathlib import Path

    if name.startswith(("./", "../")) or "/" in name:
        root = Path.cwd() if base is None else Path(base).resolve().parent
        found = str((root / name).resolve())
        hint = "build it first"
    else:
        found = ctypes.util.find_library(name) or name
        hint = f"install it, or the package that provides lib{name}"
    if found in _LIBRARIES:
        return _LIBRARIES[found]
    try:
        _LIBRARIES[found] = ctypes.CDLL(found)
    except OSError as error:
        raise MontyError(f"cannot load the library {name!r}: {error}", hint=hint) from error
    return _LIBRARIES[found]


def check_signature(node, name: str, params: list, ret: str):
    """Reject a declaration that names a C type nobody knows, before any
    library is loaded."""
    for param in params:
        if param not in PARAM_TYPES:
            raise MontyError(
                f"{name}: {param!r} is not a C type",
                node.line,
                hint=f"one of {', '.join(sorted(PARAM_TYPES))}",
            )
    if ret not in RETURN_TYPES:
        raise MontyError(
            f"{name}: {ret!r} is not a C return type",
            node.line,
            hint=f"one of {', '.join(sorted(RETURN_TYPES))}",
        )


def signature(params: list, ret: str) -> T.FnT:
    """The monty-facing type of a foreign function."""
    return T.FnT(
        tuple(PARAM_TYPES[p] for p in params),
        RETURN_TYPES[ret],
    )


def _argument(spec: str, value, name: str, index: int):
    from .values import MISSING

    if spec in ("i32", "i64"):
        if not isinstance(value, (int, float)) or isinstance(value, bool):
            raise MontyError(f"{name}: argument {index} wants a number")
        return int(value)
    if spec == "f64":
        if not isinstance(value, (int, float)) or isinstance(value, bool):
            raise MontyError(f"{name}: argument {index} wants a number")
        return float(value)
    if spec == "cstr":
        if value is MISSING:
            return None
        if not isinstance(value, str):
            raise MontyError(f"{name}: argument {index} wants a string")
        return value.encode()
    if spec == "out":
        if not isinstance(value, Cell):
            raise MontyError(f"{name}: argument {index} wants a cell to write through")
        return ctypes.byref(value.box)
    # ptr: an address, or nothing
    if value is MISSING:
        return None
    if isinstance(value, Pointer):
        return ctypes.c_void_p(value.address)
    raise MontyError(f"{name}: argument {index} wants a pointer")


def _result(spec: str, value, name: str):
    from .values import MISSING

    if spec == "nil":
        return None
    if spec in ("i32", "i64"):
        number = int(value or 0)
        if abs(number) > SAFE_INTEGER:
            raise MontyError(
                f"{name} returned {number}, which monty cannot represent exactly"
            )
        return float(number)
    if spec == "f64":
        return float(value or 0.0)
    if spec == "cstr":
        return MISSING if value is None else value.decode()
    return Pointer(value)


def bind(lib_name: str, name: str, params: list, ret: str, base=None):
    """A callable monty can hold, wrapping one C function."""
    handle = getattr(library(lib_name, base), name, None)
    if handle is None:
        raise MontyError(f"{lib_name} does not export {name!r}")
    handle.argtypes = [_CTYPES[p] for p in params]
    handle.restype = _CTYPES[ret]

    def call(*args):
        if len(args) != len(params):
            raise MontyError(f"{name} wants {len(params)} arguments, got {len(args)}")
        marshalled = [
            _argument(spec, value, name, i + 1)
            for i, (spec, value) in enumerate(zip(params, args))
        ]
        return _result(ret, handle(*marshalled), name)

    call.foreign_name = name
    return call


# The handful of builtins a program needs to work with C out-parameters.


def cell() -> Cell:
    return Cell()


def cell_ptr(box) -> Pointer:
    if not isinstance(box, Cell):
        raise MontyError("cell_ptr wants a cell")
    return Pointer(box.box.value)


def cell_str(box):
    """Read a cell as a C string, which is how a char** out parameter is
    collected."""
    from .values import MISSING

    if not isinstance(box, Cell):
        raise MontyError("cell_str wants a cell")
    if not box.box.value:
        return MISSING
    return ctypes.cast(box.box, ctypes.c_char_p).value.decode()


def ptr_of(address) -> Pointer:
    """A pointer with a given address. Some C APIs pass a small integer
    where a pointer goes; SQLITE_TRANSIENT is the constant -1."""
    if not isinstance(address, (int, float)) or isinstance(address, bool):
        raise MontyError("ptr_of wants a number")
    return Pointer(int(address))


def null() -> Pointer:
    return Pointer(0)


def is_null(pointer) -> bool:
    if not isinstance(pointer, Pointer):
        raise MontyError("is_null wants a pointer")
    return pointer.address == 0
