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
from dataclasses import dataclass

from . import types as T
from .errors import MontyError


@dataclass(frozen=True)
class Callback:
    """A function pointer a C library will call back into. Its signature
    is declared in C types, exactly like the function that takes it."""

    params: tuple
    ret: str


@dataclass(frozen=True)
class Struct:
    """A C struct passed and returned by value. Monty sees a record."""

    name: str
    fields: tuple  # ((field name, C type), ...) in declaration order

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

# A callback cannot return a string: the bytes would have to outlive the
# call, and nothing on either side owns them.
CALLBACK_RETURNS = ("i32", "i64", "f64", "ptr", "nil")


def monty_param(spec) -> T.Type:
    """The monty type a declared parameter accepts."""
    if isinstance(spec, Callback):
        return T.FnT(
            tuple(monty_param(p) for p in spec.params), monty_return(spec.ret)
        )
    if isinstance(spec, Struct):
        return T.record({name: PARAM_TYPES[kind] for name, kind in spec.fields})
    return PARAM_TYPES[spec]


def monty_return(spec) -> T.Type:
    if isinstance(spec, Struct):
        return T.record({name: PARAM_TYPES[kind] for name, kind in spec.fields})
    return RETURN_TYPES[spec]


_STRUCT_CLASSES: dict = {}


def struct_class(spec: Struct):
    """The ctypes Structure for a declared struct, built once."""
    key = (spec.name, spec.fields)
    if key not in _STRUCT_CLASSES:
        _STRUCT_CLASSES[key] = type(
            f"Struct_{spec.name}",
            (ctypes.Structure,),
            {"_fields_": [(name, _CTYPES[kind]) for name, kind in spec.fields]},
        )
    return _STRUCT_CLASSES[key]


def c_type(spec):
    if isinstance(spec, Callback):
        return ctypes.CFUNCTYPE(
            _CTYPES[spec.ret], *[_CTYPES[p] for p in spec.params]
        )
    if isinstance(spec, Struct):
        return struct_class(spec)
    return _CTYPES[spec]


# Failures raised inside a callback. C cannot be unwound through, so a
# failing callback returns a defined value and its error is re-raised the
# moment the foreign call that triggered it returns.
_PENDING: list = []

# Trampolines are kept alive for as long as the closure they wrap, because
# a library may hold the pointer long after the call that handed it over.
_TRAMPOLINES: dict = {}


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
        target = (root / name).resolve()
        if not target.exists():
            # The same declaration should load on every platform, so a
            # missing .so is allowed to mean the .dylib or .dll beside it.
            for suffix in (".so", ".dylib", ".dll"):
                sibling = target.with_suffix(suffix)
                if sibling.exists():
                    target = sibling
                    break
        found = str(target)
        hint = "build it first"
    else:
        found = ctypes.util.find_library(name) or name
        hint = f"install it, or the package that provides lib{name}"
    if found in _LIBRARIES:
        return _LIBRARIES[found]
    try:
        _LIBRARIES[found] = ctypes.CDLL(found)
    except OSError as error:
        # dlopen repeats every path it tried; when the file simply is not
        # there, one line says more.
        if not Path(found).exists():
            missing = f"there is no library at {found}" if "/" in found else f"cannot find the library {name!r}"
            raise MontyError(missing, hint=hint) from error
        raise MontyError(f"cannot load the library {name!r}: {error}", hint=hint) from error
    return _LIBRARIES[found]


def check_signature(node, name: str, params: list, ret):
    """Reject a declaration that names a C type nobody knows, before any
    library is loaded."""
    for spec in params:
        _check_param(node, name, spec)
    if not isinstance(ret, Struct) and ret not in RETURN_TYPES:
        raise MontyError(
            f"{name}: {ret!r} is not a C return type",
            node.line,
            hint=f"one of {', '.join(sorted(RETURN_TYPES))}",
        )


def _check_param(node, name: str, spec):
    if isinstance(spec, Struct):
        return
    if isinstance(spec, Callback):
        for inner in spec.params:
            if isinstance(inner, (Callback, Struct)) or inner == "out":
                raise MontyError(
                    f"{name}: a callback takes plain C values",
                    node.line,
                    hint="pass a pointer and unpack it on the other side",
                )
            _check_param(node, name, inner)
        if spec.ret not in CALLBACK_RETURNS:
            raise MontyError(
                f"{name}: a callback cannot return {spec.ret!r}",
                node.line,
                hint=f"one of {', '.join(CALLBACK_RETURNS)}; a returned string has no owner",
            )
        return
    if spec not in PARAM_TYPES:
        raise MontyError(
            f"{name}: {spec!r} is not a C type",
            node.line,
            hint=f"one of {', '.join(sorted(PARAM_TYPES))}",
        )


def signature(params: list, ret, names=()) -> T.FnT:
    """The monty-facing type of a foreign function."""
    return T.FnT(
        tuple(monty_param(p) for p in params),
        monty_return(ret),
        (),
        tuple(names),
    )


def _argument(spec, value, name: str, index: int, interpreter=None):
    from .values import MISSING

    if isinstance(spec, Callback):
        return trampoline(spec, value, name, index, interpreter)
    if isinstance(spec, Struct):
        return _to_struct(spec, value, name, index)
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


def _to_struct(spec: Struct, value, name: str, index: int):
    if not isinstance(value, dict):
        raise MontyError(f"{name}: argument {index} wants a {spec.name} record")
    missing = [f for f, _ in spec.fields if f not in value]
    if missing:
        raise MontyError(
            f"{name}: argument {index} is missing {', '.join(missing)}",
            hint=f"{spec.name} has {', '.join(f for f, _ in spec.fields)}",
        )
    built = struct_class(spec)()
    for field, kind in spec.fields:
        setattr(built, field, _argument(kind, value[field], name, index))
    return built


def _from_struct(spec: Struct, value, name: str):
    return {
        field: _result(kind, getattr(value, field), name)
        for field, kind in spec.fields
    }


def trampoline(spec: Callback, value, name: str, index: int, interpreter):
    """Wrap a monty function so C can call it.

    Two hazards are handled here, and they are the reason callbacks need
    care rather than a cast. A failure inside the callback cannot be
    thrown through a C stack frame, so it is caught, a defined value is
    returned to C, and the failure is raised again the instant the foreign
    call returns — loud, but not undefined. And the trampoline is kept
    alive as long as the function it wraps, because a library may store
    the pointer and call it long after this call has returned.
    """
    from .values import Builtin, Closure

    if not isinstance(value, (Closure, Builtin)):
        raise MontyError(f"{name}: argument {index} wants a function")
    if interpreter is None:
        raise MontyError(f"{name}: this call cannot take a callback here")

    key = (id(value), spec)
    if key in _TRAMPOLINES:
        return _TRAMPOLINES[key][1]

    def invoke(*raw):
        try:
            given = [_result(kind, arg, name) for kind, arg in zip(spec.params, raw)]
            out = interpreter.call(value, given, {}, 0)
            return _callback_result(spec.ret, out)
        except MontyError as error:
            _PENDING.append(error)
            return _callback_result(spec.ret, None)
        except Exception as error:  # noqa: BLE001 - nothing may cross into C
            _PENDING.append(MontyError(f"the callback failed: {error}"))
            return _callback_result(spec.ret, None)

    built = c_type(spec)(invoke)
    # Hold both, so neither the closure nor the trampoline is collected
    # while C may still hold the pointer.
    _TRAMPOLINES[key] = (value, built)
    return built


def _callback_result(spec: str, value):
    """What a callback hands back to C. A defined value always, so a
    failure never leaves C reading uninitialised memory."""
    from .values import MISSING

    if spec == "nil":
        return None
    if value is None or value is MISSING:
        return 0
    if spec == "f64":
        return float(value)
    if spec == "ptr":
        return value.address if isinstance(value, Pointer) else int(value)
    return int(value)


def _result(spec, value, name: str):
    from .values import MISSING

    if isinstance(spec, Struct):
        return _from_struct(spec, value, name)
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


def bind(lib_name: str, name: str, params: list, ret, base=None, names=()):
    """A callable monty can hold, wrapping one C function."""
    handle = getattr(library(lib_name, base), name, None)
    if handle is None:
        raise MontyError(f"{lib_name} does not export {name!r}")
    handle.argtypes = [c_type(p) for p in params]
    handle.restype = c_type(ret)
    takes_callback = any(isinstance(p, Callback) for p in params)

    def call(interpreter, line, *args, **given):
        if given:
            # A named argument is placed by the name the declaration gave
            # it, so a call site can say which of five pointers it means.
            placed = list(args) + [None] * (len(params) - len(args))
            for label, value in given.items():
                if label not in names:
                    raise MontyError(f"{name} has no parameter {label!r}", line)
                placed[names.index(label)] = value
            args = tuple(placed)
        if len(args) != len(params):
            raise MontyError(f"{name} wants {len(params)} arguments, got {len(args)}", line)
        marshalled = [
            _argument(spec, value, name, i + 1, interpreter)
            for i, (spec, value) in enumerate(zip(params, args))
        ]
        depth = len(_PENDING)
        try:
            returned = handle(*marshalled)
        finally:
            # A callback that failed gets its say now that the C frames
            # are gone, and anything it stacked up is cleared either way.
            if len(_PENDING) > depth:
                failure = _PENDING[depth]
                del _PENDING[depth:]
                raise MontyError(
                    f"{failure.message} (raised inside a callback given to {name})",
                    line,
                    failure.hint,
                )
        return _result(ret, returned, name)

    call.wants_interpreter = True
    call.foreign_name = name
    call.takes_callback = takes_callback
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
