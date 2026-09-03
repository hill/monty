"""Static, structured answers for programs which write Monty programs.

The Mentat keeps the checker's facts and presents them through one stable
request and response protocol. It never evaluates Monty source.
"""

from __future__ import annotations

import hashlib
import json
import os
import sys
from collections import OrderedDict
from dataclasses import dataclass, fields, is_dataclass
from pathlib import Path
from threading import RLock
from typing import Any

from . import ast as A
from . import types as T
from .check import Checker
from .errors import MontyError
from .modules import Loader
from .parser import parse
from .types import FnT, RecordT, Var, assignable, pretty_type, resolve

PROTOCOL = "monty-mentat/1"
IGNORED_NODE_FIELDS = {"line", "col", "doc", "doc_line"}
DEFINITION_NODES = (A.FnDef, A.NativeFn, A.TypeDecl, A.NativeType, A.Let)
QUERY_DOCS = {
    "describe": "Describe this protocol and its query families.",
    "holes": "List typed holes and their stable addresses.",
    "type-at": "Return the required type at one typed hole.",
    "fits": "Rank expressions which satisfy one typed hole.",
    "path": "Find short call compositions which satisfy one typed hole.",
    "surface": "List public definitions and checked types.",
    "hash": "Return one definition's source, structure, interface and closure hashes.",
    "dependents": "Return definitions which depend on one definition.",
    "changed-since": "Compare two source snapshots by checked definition.",
    "impact": "Check an unsaved source replacement and report new failures.",
}


def _digest(value: Any) -> str:
    payload = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(payload.encode()).hexdigest()


def _type_data(type_: T.Type, names: dict | None = None) -> dict:  # noqa: C901
    names = names or {}
    display = pretty_type(type_, names=names)
    alias = names.get(type_)
    if isinstance(type_, T.Prim):
        return {"display": display, "kind": "primitive", "name": type_.name}
    if isinstance(type_, T.Opaque):
        return {"display": display, "kind": "opaque", "name": type_.name}
    if isinstance(type_, T.ListT):
        return {"display": display, "kind": "list", "element": _type_data(type_.elem, names)}
    if isinstance(type_, T.StreamT):
        return {"display": display, "kind": "stream", "element": _type_data(type_.elem, names)}
    if isinstance(type_, T.SetT):
        return {"display": display, "kind": "set", "element": _type_data(type_.elem, names)}
    if isinstance(type_, T.MapT):
        return {
            "display": display,
            "kind": "map",
            "key": _type_data(type_.key, names),
            "value": _type_data(type_.value, names),
        }
    if isinstance(type_, T.TupleT):
        return {
            "display": display,
            "kind": "tuple",
            "parts": [_type_data(part, names) for part in type_.parts],
        }
    if isinstance(type_, T.DistT):
        return {
            "display": display,
            "kind": "distribution",
            "payload": _type_data(type_.payload, names),
        }
    if isinstance(type_, T.OptT):
        return {"display": display, "kind": "optional", "inner": _type_data(type_.inner, names)}
    if isinstance(type_, T.RecordT):
        out = {
            "display": display,
            "kind": "record",
            "fields": [
                {"name": name, "type": _type_data(field_type, names)}
                for name, field_type in type_.fields
            ],
        }
        if alias:
            out["name"] = alias
        return out
    if isinstance(type_, T.FnT):
        return {
            "display": display,
            "kind": "function",
            "parameters": [
                {
                    "name": type_.names[index] if index < len(type_.names) else None,
                    "required": index < type_.required,
                    "type": _type_data(parameter, names),
                }
                for index, parameter in enumerate(type_.params)
            ],
            "returns": _type_data(type_.ret, names),
        }
    if isinstance(type_, T.LitT):
        return {"display": display, "kind": "literal", "value": type_.value}
    if isinstance(type_, T.UnionT):
        return {
            "display": display,
            "kind": "union",
            "members": [_type_data(member, names) for member in type_.members],
        }
    if isinstance(type_, T.RefinedT):
        return {"display": display, "kind": "refinement", "base": _type_data(type_.base, names)}
    if isinstance(type_, (T.Var, T.TVar)):
        return {"display": display, "kind": "variable"}
    return {"display": display, "kind": type(type_).__name__}


def _last_line(node) -> int:
    if not is_dataclass(node):
        return 0
    last = getattr(node, "line", 0)
    for field in fields(node):
        value = getattr(node, field.name)
        parts = value if isinstance(value, (list, tuple)) else (value,)
        for part in parts:
            if isinstance(part, tuple):
                last = max(last, *(_last_line(item) for item in part))
            elif is_dataclass(part):
                last = max(last, _last_line(part))
    return last


def _walk_paths(value, path: str):
    if is_dataclass(value):
        yield value, path
        for field in fields(value):
            if field.name in IGNORED_NODE_FIELDS:
                continue
            child = getattr(value, field.name)
            if is_dataclass(child):
                yield from _walk_paths(child, f"{path}/{field.name}")
            elif isinstance(child, (list, tuple)):
                for index, item in enumerate(child):
                    item_path = f"{path}/{field.name}/{index}"
                    if is_dataclass(item):
                        yield from _walk_paths(item, item_path)
                    elif isinstance(item, tuple):
                        for part_index, part in enumerate(item):
                            if is_dataclass(part):
                                yield from _walk_paths(part, f"{item_path}/{part_index}")


def _definition_kind(node) -> str:
    if isinstance(node, A.TypeDecl):
        return "type"
    if isinstance(node, A.NativeType):
        return "native-type"
    if isinstance(node, A.NativeFn):
        return "native-function"
    if isinstance(node, A.FnDef):
        return "function"
    return "value"


def _definition_name(node) -> str | None:
    return getattr(node, "name", None)


def _definition_starts(source: str, nodes: list) -> list[int]:
    """Find each definition's first comment or source line."""
    lines = source.splitlines(keepends=True)
    starts = []
    floor = 0
    for node in nodes:
        start = max(0, node.line - 1)
        while start > floor and (
            not lines[start - 1].strip() or lines[start - 1].lstrip().startswith("#")
        ):
            start -= 1
        starts.append(start)
        floor = max(floor, _last_line(node))
    return starts


class _Normaliser:
    """Convert checked syntax to position-free syntax with alpha-renamed locals."""

    def __init__(self, globals_: dict[str, T.Type]):
        self.globals = globals_
        self.next_binding = 0

    def bind(self, name: str, env: dict[str, str]) -> dict[str, str]:
        bound = dict(env)
        bound[name] = f"${self.next_binding}"
        self.next_binding += 1
        return bound

    def annotation(self, value):
        if value is None:
            return None
        if isinstance(value, T.Type):
            return pretty_type(value)
        return self.value(value, {})

    def pattern(self, pattern, env: dict[str, str]):
        if isinstance(pattern, A.PBind):
            return ["PBind"], self.bind(pattern.name, env)
        if isinstance(pattern, A.PWild):
            return ["PWild"], env
        if isinstance(pattern, A.PMissing):
            return ["PMissing"], env
        if isinstance(pattern, A.PLit):
            return ["PLit", pattern.kind, pattern.value], env
        if isinstance(pattern, A.POr):
            options = []
            final = env
            for option in pattern.options:
                rendered, option_env = self.pattern(option, env)
                options.append(rendered)
                final = option_env
            return ["POr", options], final
        if isinstance(pattern, (A.PList, A.PTuple)):
            current = env
            items = []
            for item in pattern.items:
                rendered, current = self.pattern(item, current)
                items.append(rendered)
            rest = getattr(pattern, "rest", None)
            if rest is not None:
                current = self.bind(rest.name, current)
            return [type(pattern).__name__, items, rest is not None], current
        if isinstance(pattern, A.PRecord):
            current = env
            items = []
            for name, item in pattern.fields:
                rendered, current = self.pattern(item, current)
                items.append([name, rendered])
            if pattern.rest is not None:
                current = self.bind(pattern.rest.name, current)
            return ["PRecord", items, pattern.rest is not None], current
        return self.value(pattern, env), env

    def block(self, statements: list, env: dict[str, str]):
        current = dict(env)
        out = []
        for statement in statements:
            if isinstance(statement, A.Let):
                out.append(
                    ["Let", self.annotation(statement.ann), self.value(statement.value, current)]
                )
                current = self.bind(statement.name, current)
            elif isinstance(statement, A.LetPattern):
                pattern, after = self.pattern(statement.pattern, current)
                out.append(["LetPattern", pattern, self.value(statement.value, current)])
                current = after
            elif isinstance(statement, A.LetPair):
                out.append(["LetPair", self.value(statement.value, current)])
                current = self.bind(statement.first, current)
                current = self.bind(statement.second, current)
            else:
                out.append(self.value(statement, current))
        return out

    def function(self, node, env: dict[str, str]):
        current = dict(env)
        params = []
        for param in node.params:
            pattern = None
            if param.pattern is not None:
                pattern, current = self.pattern(param.pattern, current)
            elif param.name:
                current = self.bind(param.name, current)
            params.append(
                [self.annotation(param.ann), self.value(param.default, current), pattern]
            )
        return [
            type(node).__name__,
            params,
            self.annotation(node.ret_ann),
            list(getattr(node, "tyvars", ())),
            list(getattr(node, "bounds", ())),
            self.block(getattr(node, "body", []), current),
        ]

    def value(self, value, env: dict[str, str]):  # noqa: C901
        if value is None or isinstance(value, (str, int, float, bool)):
            return value
        if isinstance(value, A.Name):
            if value.ident in env:
                return ["Local", env[value.ident]]
            if value.ident in self.globals:
                return ["Global", pretty_type(self.globals[value.ident])]
            return ["Name", value.ident]
        if isinstance(value, (A.FnDef, A.FnExpr, A.NativeFn)):
            return self.function(value, env)
        if isinstance(value, A.Let):
            return ["Let", self.annotation(value.ann), self.value(value.value, env)]
        if isinstance(value, A.For):
            body_env = dict(env)
            pattern = None
            if value.pattern is not None:
                pattern, body_env = self.pattern(value.pattern, body_env)
            elif value.var:
                body_env = self.bind(value.var, body_env)
            return [
                "For",
                self.value(value.iterable, env),
                pattern,
                self.block(value.body, body_env),
            ]
        if isinstance(value, A.TestDef):
            body_env = dict(env)
            pattern = None
            if value.pattern is not None:
                pattern, body_env = self.pattern(value.pattern, body_env)
            elif value.var:
                body_env = self.bind(value.var, body_env)
            return ["TestDef", self.value(value.cases, env), pattern, self.block(value.body, body_env)]
        if isinstance(value, A.Match):
            arms = []
            for arm in value.arms:
                pattern, arm_env = self.pattern(arm.pattern, env)
                body = (
                    self.block(arm.body, arm_env)
                    if isinstance(arm.body, list)
                    else self.value(arm.body, arm_env)
                )
                arms.append([pattern, self.value(arm.guard, arm_env), body])
            return ["Match", self.value(value.subject, env), arms]
        if isinstance(value, A.If):
            return [
                "If",
                self.value(value.cond, env),
                self.block(value.then, dict(env)),
                None if value.other is None else self.block(value.other, dict(env)),
            ]
        if isinstance(value, A.While):
            return ["While", self.value(value.cond, env), self.block(value.body, dict(env))]
        if isinstance(value, A.Hook):
            return ["Hook", value.kind, self.block(value.body, dict(env))]
        if isinstance(value, A.TypeDecl):
            return ["TypeDecl", self.annotation(value.type), list(value.tyvars)]
        if isinstance(value, A.NativeType):
            return ["NativeType"]
        if isinstance(value, T.Type):
            return pretty_type(value)
        if isinstance(value, list):
            return [self.value(item, env) for item in value]
        if isinstance(value, tuple):
            return [self.value(item, env) for item in value]
        if is_dataclass(value):
            out = [type(value).__name__]
            for field in fields(value):
                if field.name in IGNORED_NODE_FIELDS:
                    continue
                out.append([field.name, self.value(getattr(value, field.name), env)])
            return out
        return repr(value)


@dataclass
class Hole:
    address: str
    required: str
    required_type: T.Type
    inferred: str
    scope: dict[str, T.Type]
    line: int
    col: int
    definition: str | None


@dataclass
class Definition:
    name: str
    kind: str
    type: str
    type_object: T.Type
    node: object
    source_hash: str
    structure_hash: str
    interface_hash: str
    closure_hash: str
    dependencies: list[str]
    line: int
    end_line: int

    def hashes(self) -> dict:
        return {
            "source": self.source_hash,
            "structure": self.structure_hash,
            "interface": self.interface_hash,
            "closure": self.closure_hash,
        }


@dataclass
class Analysis:
    source: str
    path: Path
    program: list
    checker: Checker
    diagnostics: list[dict]
    holes: list[Hole]
    definitions: list[Definition]
    source_hash: str

    def definition(self, name: str) -> Definition:
        for definition in self.definitions:
            if definition.name == name:
                return definition
        raise KeyError(name)

    def owner(self, line: int) -> str | None:
        for definition in self.definitions:
            if definition.line <= line <= definition.end_line:
                return definition.name
        return None

    def hole(self, address: str | None) -> Hole:
        if address is None and len(self.holes) == 1:
            return self.holes[0]
        exact = [hole for hole in self.holes if hole.address == address]
        if not exact and address:
            exact = [hole for hole in self.holes if hole.address.startswith(address + "/")]
        if len(exact) != 1:
            raise MentatRequestError(
                "unknown-hole",
                f"expected one hole at {address!r}, found {len(exact)}",
                {"holes": [hole.address for hole in self.holes]},
            )
        return exact[0]


def _definition_type(node, checker: Checker, result) -> T.Type:
    name = _definition_name(node)
    if isinstance(node, (A.TypeDecl, A.NativeType)):
        if name in checker.type_defs:
            return checker.type_defs[name]
        kind = "type"
    else:
        binding = checker.module.get(name)
        if binding is not None:
            return binding.type
        kind = "value"
    for occurrence in result.occs:
        if occurrence.name == name and occurrence.def_line == node.line:
            if kind == "type" and occurrence.kind != "type":
                continue
            return occurrence.type
    return Var()


def _interface_type(type_object: T.Type, names: dict) -> str:
    if isinstance(type_object, FnT):
        type_object = FnT(
            type_object.params,
            type_object.ret,
            type_object.tyvars,
            type_object.bounds,
        )
    return pretty_type(type_object, names=names)


def _build_definitions(source: str, program: list, checker: Checker, result) -> list[Definition]:
    nodes = [node for node in program if isinstance(node, DEFINITION_NODES)]
    source_lines = source.splitlines(keepends=True)
    starts = _definition_starts(source, nodes)
    global_types = {
        name: binding.type for name, binding in checker.module.items()
    }
    for occurrence in result.occs:
        if occurrence.def_line == occurrence.line and occurrence.name not in global_types:
            global_types[occurrence.name] = occurrence.type
    names_by_site = {(node.line, _definition_name(node)): _definition_name(node) for node in nodes}
    preliminary = []
    for index, node in enumerate(nodes):
        name = _definition_name(node)
        type_object = resolve(_definition_type(node, checker, result), checker.subst)
        type_text = (
            pretty_type(type_object)
            if isinstance(node, (A.TypeDecl, A.NativeType))
            else pretty_type(type_object, names=result.type_names)
        )
        fragment_end = starts[index + 1] if index + 1 < len(starts) else len(source_lines)
        fragment = "".join(source_lines[starts[index] : fragment_end])
        local_form = _Normaliser(global_types).value(node, {})
        preliminary.append(
            {
                "name": name,
                "kind": _definition_kind(node),
                "node": node,
                "type_object": type_object,
                "type": type_text,
                "source": _digest(fragment),
                "local": _digest(local_form),
                "line": node.line,
                "end": (
                    nodes[index + 1].line - 1 if index + 1 < len(nodes) else len(source.splitlines())
                ),
            }
        )

    dependencies = {item["name"]: set() for item in preliminary}
    owners = sorted(preliminary, key=lambda item: item["line"])
    for occurrence in result.occs:
        owner = next(
            (
                item
                for item in owners
                if item["line"] <= occurrence.line <= item["end"]
            ),
            None,
        )
        target = names_by_site.get((occurrence.def_line, occurrence.name))
        if owner is not None and target is not None and target != owner["name"]:
            dependencies[owner["name"]].add(target)

    structures = {item["name"]: item["local"] for item in preliminary}
    closures = _closure_hashes(structures, dependencies)
    return [
        Definition(
            name=item["name"],
            kind=item["kind"],
            type=item["type"],
            type_object=item["type_object"],
            node=item["node"],
            source_hash=item["source"],
            structure_hash=structures[item["name"]],
            interface_hash=_digest(
                {
                    "name": item["name"],
                    "kind": item["kind"],
                    "type": _interface_type(item["type_object"], result.type_names),
                }
            ),
            closure_hash=closures[item["name"]],
            dependencies=sorted(dependencies[item["name"]]),
            line=item["line"],
            end_line=item["end"],
        )
        for item in preliminary
    ]


def _closure_hashes(structures: dict[str, str], dependencies: dict[str, set[str]]) -> dict:
    """Hash the acyclic graph of strongly connected definition groups."""
    index = 0
    stack = []
    on_stack = set()
    indices = {}
    lowlinks = {}
    components = []

    def visit(name: str) -> None:
        nonlocal index
        indices[name] = index
        lowlinks[name] = index
        index += 1
        stack.append(name)
        on_stack.add(name)
        for dependency in dependencies[name]:
            if dependency not in indices:
                visit(dependency)
                lowlinks[name] = min(lowlinks[name], lowlinks[dependency])
            elif dependency in on_stack:
                lowlinks[name] = min(lowlinks[name], indices[dependency])
        if lowlinks[name] != indices[name]:
            return
        component = []
        while True:
            member = stack.pop()
            on_stack.remove(member)
            component.append(member)
            if member == name:
                break
        components.append(tuple(sorted(component)))

    for name in sorted(structures):
        if name not in indices:
            visit(name)

    component_of = {
        name: component_index
        for component_index, component in enumerate(components)
        for name in component
    }
    component_dependencies = {i: set() for i in range(len(components))}
    for name, names in dependencies.items():
        owner = component_of[name]
        component_dependencies[owner].update(
            component_of[dependency]
            for dependency in names
            if component_of[dependency] != owner
        )
    memo = {}

    def group_hash(component_index: int) -> str:
        if component_index not in memo:
            memo[component_index] = _digest(
                {
                    "members": sorted(structures[name] for name in components[component_index]),
                    "dependencies": sorted(
                        group_hash(dependency)
                        for dependency in component_dependencies[component_index]
                    ),
                }
            )
        return memo[component_index]

    return {
        name: _digest(
            {"structure": structures[name], "closure": group_hash(component_of[name])}
        )
        for name in structures
    }


def analyse_source(
    source: str,
    path: str | Path = "main.mt",
    loader: Loader | None = None,
) -> Analysis:
    path = Path(path)
    program = parse(source)
    loader = loader or Loader({path: source})
    checker = Checker(path=path, loader=loader)
    result = checker.check_program(program)
    addresses = {}
    for statement in program:
        root = _definition_name(statement) or f"statement-{statement.line}"
        for node, address in _walk_paths(statement, root):
            addresses[id(node)] = address
    holes = []
    for fact in result.holes:
        address = addresses[id(fact.node)]
        holes.append(
            Hole(
                address=address,
                required=pretty_type(fact.required, names=result.type_names),
                required_type=fact.required,
                inferred=pretty_type(fact.type, names=result.type_names),
                scope=fact.scope,
                line=fact.node.line,
                col=fact.node.col,
                definition=address.split("/", 1)[0],
            )
        )
    diagnostics = [
        {
            "line": diagnostic.line,
            "col": diagnostic.col,
            "end": diagnostic.end,
            "message": diagnostic.message,
            "hint": diagnostic.hint,
        }
        for diagnostic in result.diags
    ]
    definitions = _build_definitions(source, program, checker, result)
    return Analysis(
        source=source,
        path=path,
        program=program,
        checker=checker,
        diagnostics=diagnostics,
        holes=holes,
        definitions=definitions,
        source_hash=_digest(source),
    )


def _fits(source: T.Type, target: T.Type) -> bool:
    return assignable(T.instantiate(source), T.instantiate(target), {})


def _scope_values(hole: Hole):
    return [(name, resolve(type_, {})) for name, type_ in hole.scope.items()]


def _candidate_values(hole: Hole, names: dict) -> list[dict]:
    required = hole.required_type
    candidates = []
    values = _scope_values(hole)
    for name, type_ in values:
        if isinstance(type_, FnT):
            continue
        if _fits(type_, required):
            candidates.append(
                {
                    "expression": name,
                    "type": pretty_type(type_, names=names),
                    "kind": "local",
                    "rank": 0,
                    "reason": "exact value in scope",
                }
            )
        widened = T.widen(type_)
        if isinstance(widened, RecordT):
            for field_name, field_type in widened.fields:
                if _fits(field_type, required):
                    candidates.append(
                        {
                            "expression": f"{name}.{field_name}",
                            "type": pretty_type(field_type, names=names),
                            "kind": "field",
                            "rank": 1,
                            "reason": f"field of {name}",
                        }
                    )
    available = [(name, type_) for name, type_ in values if not isinstance(type_, FnT)]
    for name, type_ in values:
        if not isinstance(type_, FnT) or not _fits(type_.ret, required):
            continue
        if type_.required == 0:
            candidates.append(
                {
                    "expression": f"{name}()",
                    "type": pretty_type(type_.ret, names=names),
                    "kind": "call",
                    "rank": 2,
                    "reason": "call with no required arguments",
                }
            )
            continue
        arguments = []
        for parameter in type_.params[: type_.required]:
            match = next((value_name for value_name, value_type in available if _fits(value_type, parameter)), None)
            if match is None:
                break
            arguments.append(match)
        if len(arguments) == type_.required:
            candidates.append(
                {
                    "expression": f"{name}({', '.join(arguments)})",
                    "type": pretty_type(type_.ret, names=names),
                    "kind": "call",
                    "rank": 3,
                    "reason": "call from values in scope",
                }
            )
    unique = {candidate["expression"]: candidate for candidate in candidates}
    ranked = sorted(unique.values(), key=lambda candidate: (candidate["rank"], candidate["expression"]))
    for candidate in ranked:
        candidate["edit"] = {
            "at": hole.address,
            "kind": "replace-expression",
            "text": candidate["expression"],
        }
    return ranked


def _paths(hole: Hole, names: dict, limit: int = 3) -> list[dict]:
    values = _scope_values(hole)
    functions = [
        (name, type_)
        for name, type_ in values
        if isinstance(type_, FnT) and name != hole.definition and type_.required == 1
    ]
    frontier = [
        (name, type_, 0)
        for name, type_ in values
        if not isinstance(type_, FnT)
    ]
    seen = {(pretty_type(type_), expression) for expression, type_, _ in frontier}
    found = []
    for _ in range(limit + 1):
        next_frontier = []
        for expression, type_, steps in frontier:
            if _fits(type_, hole.required_type):
                found.append(
                    {
                        "expression": expression,
                        "type": pretty_type(type_, names=names),
                        "steps": steps,
                        "edit": {
                            "at": hole.address,
                            "kind": "replace-expression",
                            "text": expression,
                        },
                    }
                )
                continue
            if steps == limit:
                continue
            for function_name, function_type in functions:
                if not _fits(type_, function_type.params[0]):
                    continue
                result = function_type.ret
                composed = f"{function_name}({expression})"
                key = (pretty_type(result), composed)
                if key not in seen:
                    seen.add(key)
                    next_frontier.append((composed, result, steps + 1))
        frontier = next_frontier
    return sorted(found, key=lambda item: (item["steps"], item["expression"]))


def semantic_diff(before: str, after: str, path: str | Path = "main.mt") -> dict:
    left = analyse_source(before, path)
    right = analyse_source(after, path)
    old = {definition.name: definition for definition in left.definitions}
    new = {definition.name: definition for definition in right.definitions}
    changes = []
    for name in sorted(old.keys() & new.keys()):
        before_definition = old[name]
        after_definition = new[name]
        if before_definition.interface_hash != after_definition.interface_hash:
            change = "interface"
        elif before_definition.structure_hash != after_definition.structure_hash:
            change = "implementation"
        elif before_definition.source_hash != after_definition.source_hash:
            change = "spelling"
        elif before_definition.closure_hash != after_definition.closure_hash:
            change = "dependency"
        else:
            continue
        changes.append(
            {
                "before": name,
                "after": name,
                "change": change,
                "hashes": {
                    "before": before_definition.hashes(),
                    "after": after_definition.hashes(),
                },
            }
        )
    removed = set(old) - set(new)
    added = set(new) - set(old)
    for old_name in sorted(removed):
        match = next(
            (
                new_name
                for new_name in sorted(added)
                if old[old_name].structure_hash == new[new_name].structure_hash
            ),
            None,
        )
        if match is not None:
            changes.append(
                {
                    "before": old_name,
                    "after": match,
                    "change": "renamed",
                    "hashes": {"before": old[old_name].hashes(), "after": new[match].hashes()},
                }
            )
            removed.remove(old_name)
            added.remove(match)
    changes.extend(
        {"before": name, "after": None, "change": "removed", "hashes": {"before": old[name].hashes()}}
        for name in sorted(removed)
    )
    changes.extend(
        {"before": None, "after": name, "change": "added", "hashes": {"after": new[name].hashes()}}
        for name in sorted(added)
    )
    return {
        "definitions": changes,
        "before_hash": left.source_hash,
        "after_hash": right.source_hash,
    }


class MentatRequestError(Exception):
    def __init__(self, code: str, message: str, details: dict | None = None):
        super().__init__(message)
        self.code = code
        self.message = message
        self.details = details or {}


class Mentat:
    """A warm static-analysis service rooted at one Monty project."""

    def __init__(self, root: str | Path = ".", sources: dict[str, str] | None = None):
        self.root = Path(root).resolve()
        self.sources = sources or {}
        self.cache: OrderedDict[tuple[str, str], Analysis] = OrderedDict()
        self._lock = RLock()

    @classmethod
    def from_source(cls, source: str, path: str = "main.mt") -> Mentat:
        return cls(Path.cwd(), {path: source})

    def _path(self, relative: str) -> Path:
        path = (self.root / relative).resolve()
        if path != self.root and self.root not in path.parents:
            raise MentatRequestError("outside-root", f"path {relative!r} leaves the project root")
        return path

    def analysis(self, request: dict) -> Analysis:
        relative = str(request.get("path", "main.mt"))
        path = self._path(relative)
        source = request.get("source")
        if source is None:
            source = self.sources.get(relative)
        if source is None:
            try:
                source = path.read_text()
            except OSError as error:
                raise MentatRequestError("source-read", str(error)) from error
        if not isinstance(source, str):
            raise MentatRequestError("bad-source", "source must be a string")
        key = (str(path), _digest(source))
        with self._lock:
            if key not in self.cache:
                try:
                    self.cache[key] = analyse_source(source, path)
                except MontyError as error:
                    raise MentatRequestError(
                        "parse-error", error.message, {"line": error.line, "hint": error.hint}
                    ) from error
                if len(self.cache) > 128:
                    self.cache.popitem(last=False)
            else:
                self.cache.move_to_end(key)
            return self.cache[key]

    def _project_files(self) -> list[Path]:
        ignored = {"build", "dist", "node_modules", "__pycache__"}
        return sorted(
            path
            for path in self.root.rglob("*.mt")
            if not any(part.startswith(".") or part in ignored for part in path.relative_to(self.root).parts)
        )

    def _project_analyses(self, overrides: dict[Path, str] | None = None) -> dict[Path, Analysis]:
        overrides = {Path(path).resolve(): source for path, source in (overrides or {}).items()}
        analyses = {}
        for path in self._project_files():
            source = overrides.get(path.resolve(), path.read_text())
            analyses[path] = analyse_source(source, path, Loader(overrides))
        return analyses

    def ask(self, request: dict) -> dict:  # noqa: C901
        if not isinstance(request, dict):
            return self._error("bad-request", "a request is a JSON object")
        query = request.get("ask")
        try:
            if query == "describe":
                answer = {
                    "queries": {
                        name: {"description": description, "runs_code": False}
                        for name, description in QUERY_DOCS.items()
                    }
                }
            elif query == "holes":
                analysis = self.analysis(request)
                names = analysis.checker.result.type_names
                answer = {
                    "holes": [
                        {
                            "address": hole.address,
                            "definition": hole.definition,
                            "inferred": hole.inferred,
                            "location": {"line": hole.line, "col": hole.col},
                            "required": hole.required,
                            "type_data": _type_data(hole.required_type, names),
                        }
                        for hole in analysis.holes
                    ],
                    "source": {
                        "path": str(request.get("path", "main.mt")),
                        "hash": analysis.source_hash,
                    },
                }
            elif query == "surface":
                analysis = self.analysis(request)
                answer = {
                    "definitions": [
                        {
                            "kind": definition.kind,
                            "name": definition.name,
                            "type": definition.type,
                            "type_data": _type_data(
                                definition.type_object, analysis.checker.result.type_names
                            ),
                        }
                        for definition in analysis.definitions
                        if not definition.name.startswith("_")
                    ],
                    "source": {
                        "path": str(request.get("path", "main.mt")),
                        "hash": analysis.source_hash,
                    },
                }
            elif query in ("type-at", "fits", "path"):
                analysis = self.analysis(request)
                hole = analysis.hole(request.get("at"))
                answer = {
                    "at": hole.address,
                    "required": hole.required,
                    "type_data": _type_data(hole.required_type, analysis.checker.result.type_names),
                    "source": {"path": str(request.get("path", "main.mt")), "hash": analysis.source_hash},
                }
                if query == "fits":
                    answer["candidates"] = _candidate_values(hole, analysis.checker.result.type_names)
                elif query == "path":
                    limit = request.get("depth", 3)
                    if not isinstance(limit, int) or not 0 <= limit <= 6:
                        raise MentatRequestError("bad-depth", "depth must be a whole number from 0 to 6")
                    answer["paths"] = _paths(hole, analysis.checker.result.type_names, limit)
            elif query == "hash":
                analysis = self.analysis(request)
                definition = analysis.definition(str(request.get("of", "")))
                answer = {
                    "definition": definition.name,
                    "hashes": definition.hashes(),
                    "source": {
                        "path": str(request.get("path", "main.mt")),
                        "hash": analysis.source_hash,
                    },
                }
            elif query == "dependents":
                analysis = self.analysis(request)
                name = str(request.get("of", ""))
                analysis.definition(name)
                transitive = bool(request.get("transitive", False))
                dependents, sites = self._project_dependents(
                    analysis.path.resolve(), name, transitive
                )
                if not dependents:
                    local = self._dependents(analysis, name, transitive)
                    dependents = local
                    sites = [
                        {
                            "path": str(request.get("path", "main.mt")),
                            "definition": definition,
                        }
                        for definition in local
                    ]
                answer = {
                    "definition": name,
                    "dependents": dependents,
                    "sites": sites,
                    "source": {
                        "path": str(request.get("path", "main.mt")),
                        "hash": analysis.source_hash,
                    },
                }
            elif query == "changed-since":
                before = request.get("before")
                after = request.get("after")
                if not isinstance(before, dict) or not isinstance(after, dict):
                    raise MentatRequestError("bad-snapshot", "before and after must be objects")
                left = self.analysis(before)
                right = self.analysis(after)
                answer = semantic_diff(left.source, right.source, left.path)
            elif query == "impact":
                analysis = self.analysis(request)
                relative = str(request.get("path", "main.mt"))
                before = self.analysis({"path": relative})
                diff = semantic_diff(before.source, analysis.source, analysis.path)
                changed_path = self._path(relative)
                before_project = self._project_analyses()
                after_project = self._project_analyses({changed_path: analysis.source})
                before_diags = {
                    (str(path.relative_to(self.root)), item["line"], item["col"], item["message"])
                    for path, file_analysis in before_project.items()
                    for item in file_analysis.diagnostics
                }
                diagnostics = []
                for path, file_analysis in after_project.items():
                    shown_path = str(path.relative_to(self.root))
                    for item in file_analysis.diagnostics:
                        key = (shown_path, item["line"], item["col"], item["message"])
                        if key in before_diags:
                            continue
                        diagnostics.append(
                            {
                                **item,
                                "path": shown_path,
                                "definition": file_analysis.owner(item["line"]),
                            }
                        )
                answer = {
                    "interface_changes": sorted(
                        change["after"] or change["before"]
                        for change in diff["definitions"]
                        if change["change"] in ("interface", "renamed", "removed", "added")
                    ),
                    "diagnostics": diagnostics,
                    "diff": diff["definitions"],
                    "before_hash": before.source_hash,
                    "after_hash": analysis.source_hash,
                }
            else:
                raise MentatRequestError(
                    "unknown-query",
                    f"unknown Mentat query {query!r}",
                    {
                        "queries": [
                            *QUERY_DOCS,
                            "dependents", "changed-since", "impact",
                        ]
                    },
                )
        except KeyError as error:
            return self._error("unknown-definition", f"unknown definition {error.args[0]!r}")
        except MentatRequestError as error:
            return self._error(error.code, error.message, error.details)
        except (MontyError, OSError) as error:
            message = error.message if isinstance(error, MontyError) else str(error)
            return self._error("analysis-error", message)
        except Exception as error:
            if os.environ.get("MONTY_DEBUG"):
                raise
            return self._error("internal-error", str(error))
        response = {
            "protocol": PROTOCOL,
            "ok": True,
            "ask": query,
            "complete": True,
            **answer,
        }
        return self._budget(response, request.get("budget"))

    def _dependents(self, analysis: Analysis, name: str, transitive: bool) -> list[str]:
        reverse = {definition.name: set() for definition in analysis.definitions}
        for definition in analysis.definitions:
            for dependency in definition.dependencies:
                reverse.setdefault(dependency, set()).add(definition.name)
        found = set(reverse.get(name, ()))
        if transitive:
            frontier = list(found)
            while frontier:
                current = frontier.pop()
                for dependent in reverse.get(current, ()):
                    if dependent not in found:
                        found.add(dependent)
                        frontier.append(dependent)
        return sorted(found)

    def _project_dependents(  # noqa: C901 - one pass builds every graph edge kind
        self, target_path: Path, name: str, transitive: bool
    ) -> tuple[list[str], list[dict]]:
        from .modules import resolve as resolve_module
        from .modules import sources as module_sources

        analyses = self._project_analyses()
        graph = {
            (path.resolve(), definition.name): set()
            for path, analysis in analyses.items()
            for definition in analysis.definitions
        }
        for path, analysis in analyses.items():
            owner_path = path.resolve()
            for definition in analysis.definitions:
                graph[(owner_path, definition.name)].update(
                    (owner_path, dependency) for dependency in definition.dependencies
                )
            aliases = {}
            for statement in analysis.program:
                if not isinstance(statement, A.Use):
                    continue
                try:
                    aliases[statement.alias] = resolve_module(statement.path, path)
                except MontyError:
                    continue
            nodes = (
                item
                for statement in analysis.program
                for item in _walk_paths(statement, "program")
            )
            for node, _ in nodes:
                if not (
                    isinstance(node, (A.Attr, A.Method))
                    and isinstance(node.obj, A.Name)
                    and node.obj.ident in aliases
                ):
                    continue
                owner = analysis.owner(node.line)
                if owner is None:
                    continue
                module = aliases[node.obj.ident]
                candidates = module_sources(module)
                target = next(
                    (
                        (candidate.resolve(), node.name)
                        for candidate in candidates
                        if (candidate.resolve(), node.name) in graph
                    ),
                    None,
                )
                if target is not None:
                    graph[(owner_path, owner)].add(target)

        target = (target_path, name)
        reverse = {node: set() for node in graph}
        for owner, dependencies in graph.items():
            for dependency in dependencies:
                reverse.setdefault(dependency, set()).add(owner)
        found = set(reverse.get(target, ()))
        if transitive:
            frontier = list(found)
            while frontier:
                current = frontier.pop()
                for dependent in reverse.get(current, ()):
                    if dependent not in found:
                        found.add(dependent)
                        frontier.append(dependent)
        ordered = sorted(found, key=lambda item: (str(item[0]), item[1]))
        sites = [
            {"path": str(path.relative_to(self.root)), "definition": definition}
            for path, definition in ordered
        ]
        shown = [
            definition
            if path == target_path
            else f"{path.relative_to(self.root)}::{definition}"
            for path, definition in ordered
        ]
        return shown, sites

    def _budget(self, response: dict, budget) -> dict:
        if budget is None:
            return response
        if not isinstance(budget, int) or budget < 64:
            return self._error("bad-budget", "budget must be a whole number of at least 64 bytes")
        collection = next(
            (key for key in ("candidates", "paths", "definitions", "dependents", "diagnostics", "diff") if key in response),
            None,
        )
        if collection is None:
            return response
        while response[collection] and len(json.dumps(response, separators=(",", ":"))) > budget:
            response[collection].pop()
            response["complete"] = False
        if len(json.dumps(response, separators=(",", ":"))) > budget:
            response.pop("type_data", None)
            if isinstance(response.get("source"), dict):
                response["source"].pop("path", None)
        if len(json.dumps(response, separators=(",", ":"))) > budget:
            response["complete"] = False
        return response

    @staticmethod
    def _error(code: str, message: str, details: dict | None = None) -> dict:
        error = {"code": code, "message": message}
        if details:
            error["details"] = details
        return {
            "protocol": PROTOCOL,
            "ok": False,
            "complete": True,
            "error": error,
        }


def serve_mentat(root: str | Path = ".") -> int:
    """Serve one JSON request and response per line on standard streams."""
    protocol = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8")
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    mentat = Mentat(root)
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            request = json.loads(line)
        except json.JSONDecodeError as error:
            reply = mentat._error("malformed-json", str(error))
        else:
            reply = mentat.ask(request)
        protocol.write(json.dumps(reply, separators=(",", ":"), ensure_ascii=False) + "\n")
        protocol.flush()
    return 0
