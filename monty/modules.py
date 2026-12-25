"""Loading one monty file or package from another.

A package is a directory, imported by path and namespaced by its last
segment, the way Go does it. Loading comes in two halves, and the split
matters: `check` parses and type-checks without running anything, so
`monty lint` and the language server stay side-effect free, while `load`
additionally executes a module's top level for `run` and `test`.
"""

from dataclasses import dataclass, field
from pathlib import Path

from . import ast as A
from . import types as T
from .cells import _walk_statements
from .check import Checker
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


PACKAGES_DIR = "monty_packages"


def importer_dir(importer: Path | None) -> Path:
    if importer is None:
        return Path.cwd()
    resolved = Path(importer).resolve()
    return resolved if resolved.is_dir() else resolved.parent


def search_path(importer: Path | None) -> list[Path]:
    """Where a package spec is looked for, in order: an explicit override,
    then a monty_packages directory beside the code or above it, then the
    ones installed for this user."""
    import os

    found = [Path(p) for p in os.environ.get("MONTY_PATH", "").split(os.pathsep) if p]
    start = importer_dir(importer)
    found.extend(
        parent / PACKAGES_DIR
        for parent in [start, *start.parents]
        if (parent / PACKAGES_DIR).is_dir()
    )
    found.append(Path.home() / ".monty" / PACKAGES_DIR)
    return found


# The packages that ship beside the interpreter, so `use "std"` works with
# nothing installed. Named one by one because the directory they sit in
# also holds the interpreter, the tests and the docs, and none of those is
# a package a program should be able to reach.
STDLIB = ("sys", "web", "math", "chroma", "robot")
STDLIB_ROOT = Path(__file__).resolve().parent.parent


def _first_module(candidates) -> Path | None:
    for candidate in candidates:
        if candidate.exists():
            return candidate
        with_ext = candidate.with_suffix(".mt")
        if with_ext.exists():
            return with_ext
    return None


def resolve(spec: str, importer: Path | None) -> Path:
    """Find a module. A spec beginning with ./ or ../ is a path relative to
    the importing file, because code is located relative to code. Anything
    else names a package and is looked for on the search path."""
    if spec.startswith(("./", "../")):
        base = importer_dir(importer)
        found = _first_module([(base / spec).resolve()])
        if found is not None:
            return found
        raise MontyError(
            f"no module at {spec!r}", hint="the path is relative to this file"
        )
    roots = search_path(importer)
    if spec in STDLIB:
        roots.append(STDLIB_ROOT)
    found = _first_module(root / spec for root in roots)
    if found is not None:
        return found
    looked = ", ".join(str(root) for root in roots) or "nowhere"
    raise MontyError(
        f"no package named {spec!r}",
        hint=f"looked in {looked}; a relative import starts with ./",
    )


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


def autouse(stmts: list, importer: Path | None, known=frozenset()) -> list:
    """Implicit `use` for eval and the REPL. A bare unknown name that
    resolves as a package on the search path imports itself, which is
    bun's auto-install without the network. Files stay explicit."""
    references: set = set()
    try:
        _walk_statements(stmts, set(), references, set())
    except Exception:  # noqa: BLE001 - a walk failure just means no sugar
        return stmts
    declared = {stmt.alias for stmt in stmts if isinstance(stmt, A.Use)} | set(known)
    uses = []
    for name in sorted(references - declared):
        if not name.isidentifier():
            continue
        try:
            resolve(name, importer)
        except MontyError:
            continue
        uses.append(A.Use(name, name))
    return uses + stmts


class ImportCycle(MontyError):
    """Raised through every enclosing module unwrapped, because the cycle
    is the whole story and each wrapper would bury it deeper."""


class Loader:
    """Caches modules by resolved path and refuses cycles."""

    def __init__(self, source_overrides: dict[Path, str] | None = None):
        self.checked: dict[Path, Module] = {}
        self.stack: list[Path] = []
        self.source_overrides = {
            Path(path).resolve(): source
            for path, source in (source_overrides or {}).items()
        }

    def source_text(self, target: Path) -> str:
        """Read a module, with in-memory source replacing named files.

        Static tools use this boundary to check an edit before it reaches
        disk. Runtime loaders normally have no overrides.
        """
        return "\n".join(
            self.source_overrides.get(source.resolve(), source.read_text())
            for source in sources(target)
        )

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
        module = Module(target)
        self.stack.append(target)
        try:
            checker = Checker(path=target, loader=self)
            text = self.source_text(target)
            result = checker.check_program(parse(text))
            if result.diags:
                first = result.diags[0]
                if first.cycle:
                    raise ImportCycle(first.message)
                raise MontyError(
                    f"{target.name} does not check: {first.message}",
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
        from .interp import Interpreter  # the interpreter loads packages through this module

        self._guard(module.path)
        self.stack.append(module.path)
        try:
            interpreter = Interpreter(path=module.path, loader=self)
            text = self.source_text(module.path)
            interpreter.run(text)
        finally:
            self.stack.pop()
        module.env = interpreter.globals
        return module
