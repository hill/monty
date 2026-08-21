from dataclasses import dataclass, field


@dataclass
class Node:
    line: int = field(default=0, kw_only=True)
    col: int = field(default=0, kw_only=True)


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
class Name(Node):
    ident: str

@dataclass
class ListLit(Node):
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
class Call(Node):
    fn: Node
    args: list
    named: list  # (name, expr)

@dataclass
class Method(Node):
    obj: Node
    name: str
    args: list
    named: list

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


# Statements
@dataclass
class Param:
    name: str
    ann: object  # types.Type, required by the checker
    line: int = 0
    col: int = 0

@dataclass
class Let(Node):
    name: str
    value: Node
    ann: object | None = None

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

@dataclass
class If(Node):
    cond: Node
    then: list
    other: list | None

@dataclass
class For(Node):
    var: str
    iterable: Node
    body: list
    var_col: int = 0

@dataclass
class Return(Node):
    value: Node | None

@dataclass
class ExprStmt(Node):
    expr: Node
