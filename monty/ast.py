from dataclasses import dataclass, field, fields, is_dataclass


@dataclass
class Node:
    line: int = field(default=0, kw_only=True)
    col: int = field(default=0, kw_only=True)
    # The line of the token that closes the node, for the statements whose
    # body is a block. A comment between the last statement and the `}`
    # belongs inside the block, and nothing else records where the `}` is.
    end: int = field(default=0, kw_only=True)


def last_line(node) -> int:
    """The last source line any part of a node was written on."""
    if isinstance(node, (list, tuple)):
        return max((last_line(item) for item in node), default=0)
    if not is_dataclass(node):
        return 0
    lines = [last_line(getattr(node, f.name)) for f in fields(node)]
    return max([getattr(node, "line", 0), *lines])


# Expressions
@dataclass
class Num(Node):
    value: float

@dataclass
class Dur(Node):
    seconds: float

@dataclass
class Str(Node):
    value: str

@dataclass
class Bool(Node):
    value: bool

@dataclass
class Missing(Node):
    pass

@dataclass
class Hole(Node):
    """A typed gap which static analysis accepts and execution refuses."""


@dataclass
class FString(Node):
    parts: list  # ("text", Str) and ("expr", node) in order

@dataclass
class FnExpr(Node):
    params: list  # of Param
    body: list
    ret_ann: object | None = None
    arrow: bool = False  # written fn(x) => expr; body is [Return(expr)]

@dataclass
class Name(Node):
    ident: str

@dataclass
class ListLit(Node):
    items: list

@dataclass
class TupleLit(Node):
    items: list

@dataclass
class RecordLit(Node):
    fields: list  # (name, expr)

@dataclass
class Unary(Node):
    op: str
    operand: Node

@dataclass
class Binary(Node):
    op: str  # + - * / % == != < <= > >= and or in ~ @
    left: Node
    right: Node

@dataclass
class Near(Node):
    """a near b, close enough to act on. The optional within clause
    states the tolerance; without it each kind supplies an honest
    default."""
    left: Node
    right: Node
    within: object = None  # Node | None

@dataclass
class Call(Node):
    fn: Node
    args: list
    named: list  # (name, expr)
    # "" for an ordinary call. "call" or "bare" when written x |> f(...) or
    # x |> f, either way with args[0] holding the piped value. Which of the
    # two is the author's, and the formatter gives it back unchanged.
    piped: str = ""

@dataclass
class Method(Node):
    obj: Node
    name: str
    args: list
    named: list
    piped: str = ""

@dataclass
class Attr(Node):
    obj: Node
    name: str

@dataclass
class Index(Node):
    obj: Node
    index: Node

@dataclass
class Slice(Node):
    obj: Node
    start: Node | None
    stop: Node | None

@dataclass
class Span(Node):
    """One axis of a two-key subscript, when that axis is a slice."""
    start: Node | None
    stop: Node | None

@dataclass
class Pick(Node):
    """img[x, y]. Each axis is an expression or a Span, and an axis given
    as an expression drops out of the result."""
    obj: Node
    x: Node  # Node or Span
    y: Node  # Node or Span

@dataclass
class As(Node):
    expr: Node
    type: object  # types.Type, may contain NamedT until the checker resolves it
    optional: bool = False

@dataclass
class IfExpr(Node):
    """if c { a } else { b }, one expression a side. The statement form
    holds blocks; this holds values, so it stays on one line and both
    sides have to produce something."""
    cond: Node
    then: Node
    other: Node


# Statements
@dataclass
class Param(Node):
    name: str
    ann: object  # types.Type, required by the checker
    default: object = None  # expression evaluated in the defining scope
    pattern: object = None  # a destructuring pattern instead of a plain name


# Destructuring patterns, the irrefutable subset of docs/patterns.md.

@dataclass
class PBind(Node):
    name: str

@dataclass
class PRecord(Node):
    fields: list  # (field_name, pattern)
    rest: object = None  # a PBind gathering the remaining fields

@dataclass
class PList(Node):
    items: list  # patterns
    rest: object = None  # a PBind gathering the remaining elements


@dataclass
class PTuple(Node):
    items: list  # patterns, one per position, no rest


# Refutable patterns, which only a match may use.


@dataclass
class PWild(Node):
    pass


@dataclass
class PLit(Node):
    value: object
    kind: str  # num str bool dur


@dataclass
class PMissing(Node):
    pass


@dataclass
class POr(Node):
    options: list  # patterns; every option must bind the same names


@dataclass
class Arm(Node):
    pattern: Node
    guard: object  # an expression, or None
    body: object  # an expression, or a list of statements


@dataclass
class Match(Node):
    """match subject { pattern [if guard] => arm ... }. The first matching
    arm wins, and the checker proves the arms cover every shape."""

    subject: Node
    arms: list

@dataclass
class Let(Node):
    name: str
    value: Node
    ann: object | None = None
    doc: str | None = None
    doc_line: int = 0

@dataclass
class LetPattern(Node):
    """let {vendor, total} = receipt, or let [a, ...rest] = xs"""
    pattern: object
    value: Node
    doc: str | None = None
    doc_line: int = 0

@dataclass
class LetPair(Node):
    """let value, issues = expr as T. Binding the issues is what keeps a
    failed conversion from raising."""
    first: str
    second: str
    value: Node  # an As
    second_col: int = 0

@dataclass
class Assign(Node):
    target: Node  # Name, Index or Attr
    value: Node

@dataclass
class FnDef(Node):
    name: str
    params: list  # of Param
    body: list
    ret_ann: object | None = None
    tyvars: tuple = ()  # type parameter names, fn head[T](...)
    bounds: tuple = ()  # ((name, bound), ...) for the ones written T: ord
    arrow: bool = False  # written fn name(x) => expr; body is [Return(expr)]
    doc: str | None = None
    doc_line: int = 0

@dataclass
class If(Node):
    cond: Node
    then: list
    other: list | None

@dataclass
class For(Node):
    var: str  # "" when pattern is set
    iterable: Node
    body: list
    var_col: int = 0
    pattern: object = None  # a destructuring pattern instead of a name

@dataclass
class Break(Node):
    pass

@dataclass
class Continue(Node):
    pass

@dataclass
class While(Node):
    cond: Node
    body: list

@dataclass
class Return(Node):
    value: Node | None

@dataclass
class Yield(Node):
    value: Node

@dataclass
class TestDef(Node):
    """test "name" { ... }, or the parameterized form
    test "name" for <pattern> in <cases> { ... }, which runs the body once
    per case and reports each as its own test."""
    name: str
    body: list
    var: str = ""  # "" when pattern is set, or when there are no cases
    var_col: int = 0
    pattern: object = None
    cases: Node | None = None  # the list expression after `in`

@dataclass
class ForeignStruct(Node):
    """struct Point { x: f64, y: f64 }: a C struct passed by value, which
    monty sees as a record."""
    name: str
    fields: list  # (field name, C type name)

@dataclass
class ForeignFn(Node):
    """One C function inside a foreign block. The types are C spellings;
    the monty-facing signature is derived from them."""
    name: str
    params: list  # (parameter name, C type spec)
    ret: object

@dataclass
class Foreign(Node):
    """foreign "sqlite3" { ... }: a shared library and what monty wants
    from it."""
    lib: str
    decls: list

@dataclass
class NativeType(Node):
    """native type Db: an opaque handle a package's Python half supplies."""
    name: str
    doc: str | None = None
    doc_line: int = 0

@dataclass
class NativeFn(Node):
    """native fn open(path: str) -> Db: a signature the checker trusts and
    the Python half implements. The declaration is the source of truth, so
    checking never has to import anything."""
    name: str
    params: list
    ret_ann: object | None = None
    tyvars: tuple = ()
    bounds: tuple = ()
    doc: str | None = None
    doc_line: int = 0

@dataclass
class Use(Node):
    """use "packages/sqlite" as sqlite. The alias defaults to the last
    path segment, and is always required to reach the module's names."""
    path: str
    alias: str

@dataclass
class Hook(Node):
    """before { ... } / after { ... }: setup and teardown that run in each
    test's own scope, so what before declares, the test can see."""
    kind: str  # "before" or "after"
    body: list

@dataclass
class Assert(Node):
    """assert <expr>, or assert fails { ... } which passes when the block
    raises. One node, discriminated by which field is set."""
    expr: Node | None
    body: list | None = None


def pattern_names(pat):
    """Every name a destructuring pattern binds."""
    match pat:
        case PBind(name=name):
            yield name
        case POr(options=options):
            # Every option binds the same names, so the first speaks for all.
            if options:
                yield from pattern_names(options[0])
        case PRecord(fields=fields, rest=rest):
            for _, sub in fields:
                yield from pattern_names(sub)
            if rest is not None:
                yield rest.name
        case PList(items=items, rest=rest):
            for sub in items:
                yield from pattern_names(sub)
            if rest is not None:
                yield rest.name
        case PTuple(items=items):
            for sub in items:
                yield from pattern_names(sub)


def has_yield(stmts: list) -> bool:
    """Does this body yield? Nested fn bodies do not count."""
    for s in stmts:
        match s:
            case Yield():
                return True
            case If(then=then, other=other):
                if has_yield(then) or (other is not None and has_yield(other)):
                    return True
            case For(body=body) | While(body=body):
                if has_yield(body):
                    return True
    return False


def has_hole(value) -> bool:
    """Whether an AST value contains a typed hole."""
    if isinstance(value, Hole):
        return True
    if isinstance(value, Node):
        return any(has_hole(part) for part in vars(value).values())
    if isinstance(value, (list, tuple)):
        return any(has_hole(part) for part in value)
    return False

@dataclass
class TypeDecl(Node):
    name: str
    type: object  # types.Type, may contain NamedT and AndT
    tyvars: tuple = ()  # type parameter names, type Pair[T] = ...
    doc: str | None = None
    doc_line: int = 0

@dataclass
class ExprStmt(Node):
    expr: Node
