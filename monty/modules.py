"""Loading one monty file or package from another.

A package is a directory, imported by path and namespaced by its last
segment, the way Go does it. Loading comes in two halves, and the split
matters: `check` parses and type-checks without running anything, so
`monty lint` and the language server stay side-effect free, while `load`
additionally executes a module's top level for `run` and `test`.
"""

from dataclasses import dataclass, field
from pathlib import Path

from . import types as T
from .errors import MontyError
from .parser import parse


@dataclass
class Module:
    """A checked, and possibly loaded, monty module."""

    path: Path
    values: dict = field(default_factory=dict)  # name -> Binding, for the checker
    types: dict = field(default_factory=dict)  # name -> resolved type
    record: T.RecordT | None = None  # the namespace's type
    env: object = None  # the runtime Env, once loaded

    @property
    def loaded(self) -> bool:
        return self.env is not None


def default_alias(path: str) -> str:
    """The namespace a bare `use` binds: the last path segment, minus any
    extension, with dashes folded to underscores."""
    stem = Path(path).stem or Path(path).name
    return stem.replace("-", "_")


def sources(target: Path) -> list[Path]:
    """The files a module is made of. A directory is one module built from
    every .mt file directly inside it, in name order."""
    if target.is_dir():
        found = sorted(p for p in target.glob("*.mt") if not p.name.startswith("_"))
        if not found:
            raise MontyError(f"no .mt files in the package {target}")
        return found
    return [target]


def resolve(spec: str, importer: Path | None) -> Path:
    """Resolve an import path against the importing file's directory, not
    the working directory: code is located relative to code."""
    base = Path.cwd() if importer is None else Path(importer).resolve().parent
    target = (base / spec).resolve()
    if target.exists():
        return target
    with_ext = target.with_suffix(".mt")
    if with_ext.exists():
        return with_ext
    raise MontyError(f"no module at {spec!r}", hint="the path is relative to this file")


def native_path(target: Path) -> Path | None:
    """A module's Python half, if it has one. A package directory keeps it
    in native.py; a single file uses its own name."""
    candidates = (
        [target / "native.py"]
        if target.is_dir()
        else [target.with_suffix(".py"), target.parent / "native.py"]
    )
    return next((c for c in candidates if c.exists()), None)


def load_native(target: Path):
    """Import a package's Python half. Only `load` reaches this, never
    `check`, so linting a project never imports anything."""
    source = native_path(target)
    if source is None:
        return None
    import importlib.util

    name = f"monty_native_{source.parent.name}_{source.stem}"
    spec = importlib.util.spec_from_file_location(name, source)
    if spec is None or spec.loader is None:
        raise MontyError(f"cannot load the native module {source}")
    module = importlib.util.module_from_spec(spec)
    try:
        spec.loader.exec_module(module)
    except Exception as error:
        raise MontyError(f"{source.name} failed to load: {error}") from error
    return module


class ImportCycle(MontyError):
    """Raised through every enclosing module unwrapped, because the cycle
    is the whole story and each wrapper would bury it deeper."""


class Loader:
    """Caches modules by resolved path and refuses cycles."""

    def __init__(self):
        self.checked: dict[Path, Module] = {}
        self.stack: list[Path] = []

    def _guard(self, target: Path):
        if target in self.stack:
            cycle = [p.name for p in self.stack[self.stack.index(target):]] + [target.name]
            raise ImportCycle("import cycle: " + " -> ".join(cycle))

    def check(self, spec: str, importer: Path | None) -> Module:
        """Parse and check a module. Runs no user code."""
        target = resolve(spec, importer)
        if target in self.checked:
            return self.checked[target]
        self._guard(target)
        from .check import Checker

        module = Module(target)
        self.stack.append(target)
        try:
            checker = Checker(path=target, loader=self)
            for source in sources(target):
                result = checker.check_program(parse(source.read_text()))
                if result.diags:
                    first = result.diags[0]
                    if first.cycle:
                        raise ImportCycle(first.message)
                    raise MontyError(
                        f"{source.name} does not check: {first.message}",
                        hint="run monty lint for the full report",
                    )
        finally:
            self.stack.pop()
        module.values = {
            name: binding
            for name, binding in checker.module.items()
            if not name.startswith("_")
        }
        module.types = {
            name: t for name, t in checker.type_defs.items() if not name.startswith("_")
        }
        module.record = T.record({n: b.type for n, b in module.values.items()})
        self.checked[target] = module
        return module

    def load(self, spec: str, importer: Path | None) -> Module:
        """Check a module, then execute its top level exactly once."""
        module = self.check(spec, importer)
        if module.loaded:
            return module
        from .interp import Interpreter

        self._guard(module.path)
        self.stack.append(module.path)
        try:
            interpreter = Interpreter(path=module.path, loader=self)
            for source in sources(module.path):
                interpreter.run(source.read_text())
        finally:
            self.stack.pop()
        module.env = interpreter.globals
        return module
