"""Every built-in method's type, written once in monty's own notation.

The checker, the runtime arity guard and the editor all read this table,
so a method has one signature rather than one per reader.

A line reads `receiver.name(params) -> return | doc`. Parameters are
named, `?` marks one that may be left out, and a bare `*` starts the
ones a caller must pass by name. Type variables are single capitals,
bound to the receiver's element type where the receiver has one.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

# Type expressions parse into these, not into monty types. The table has
# to describe `T[]` before any list exists, so it holds shapes and the
# checker binds them to real types when it has a receiver in hand.


@dataclass(frozen=True)
class TVar:
    name: str


@dataclass(frozen=True)
class TName:
    name: str


@dataclass(frozen=True)
class TList:
    elem: object


@dataclass(frozen=True)
class TOpt:
    inner: object


@dataclass(frozen=True)
class TApp:
    name: str
    args: tuple


@dataclass(frozen=True)
class TFn:
    params: tuple
    ret: object


@dataclass(frozen=True)
class TRecord:
    fields: tuple


@dataclass(frozen=True)
class Param:
    name: str
    type: object
    optional: bool = False
    named_only: bool = False

    def render(self) -> str:
        mark = "?" if self.optional else ""
        return f"{self.name}{mark}: {render(self.type)}"


@dataclass(frozen=True)
class Sig:
    recv: str
    name: str
    params: tuple
    ret: object
    doc: str

    @property
    def key(self) -> str:
        """The receiver this dispatches on. A method may need a narrower
        receiver than it dispatches on, so `sum` says `num[]` and still
        answers on any list, where it reports the mismatch itself."""
        if self.recv.endswith("[]"):
            return "T[]"
        for name in ("Stream", "Table", "Column"):
            if self.recv.startswith(f"{name}["):
                return f"{name}[T]"
        return self.recv

    @property
    def arities(self) -> tuple:
        """The positional counts a call may have, for the runtime guard."""
        positional = [p for p in self.params if not p.named_only]
        least = sum(1 for p in positional if not p.optional)
        return tuple(range(least, len(positional) + 1))

    def render(self) -> str:
        shown = [p.render() for p in self.params if not p.named_only]
        keyword = [p.render() for p in self.params if p.named_only]
        if keyword:
            shown.append("*")
            shown.extend(keyword)
        return f"{self.recv}.{self.name}({', '.join(shown)}) -> {render(self.ret)}"


def render(t) -> str:
    if isinstance(t, (TVar, TName)):
        return t.name
    if isinstance(t, TList):
        return f"{render(t.elem)}[]"
    if isinstance(t, TOpt):
        return f"{render(t.inner)}?"
    if isinstance(t, TApp):
        return f"{t.name}[{', '.join(render(a) for a in t.args)}]"
    if isinstance(t, TFn):
        return f"fn({', '.join(render(p) for p in t.params)}) -> {render(t.ret)}"
    if isinstance(t, TRecord):
        inner = ", ".join(f"{n}: {render(f)}" for n, f in t.fields)
        return "{" + inner + "}"
    raise ValueError(f"cannot render {t!r}")


PRIMS = frozenset({"num", "str", "bool", "dur", "nil", "missing", "any"})
GENERIC = frozenset({"Stream", "Dist", "Map", "Set", "Table", "Column"})


def parse_type(text: str):
    """Parse one type expression. Suffixes bind tighter than a function
    arrow, so `fn(T) -> U[]` returns a list and is not a list of
    functions."""
    text = text.strip()
    if not text:
        raise ValueError("empty type")
    if text.startswith("fn("):
        depth, cut = 0, None
        for i, ch in enumerate(text):
            depth += (ch == "(") - (ch == ")")
            if depth == 0 and ch == ")":
                cut = i
                break
        if cut is None:
            raise ValueError(f"unbalanced parentheses in {text!r}")
        inner = text[3:cut].strip()
        rest = text[cut + 1 :].strip()
        if not rest.startswith("->"):
            raise ValueError(f"a fn type needs a return in {text!r}")
        params = tuple(parse_type(p) for p in split_top(inner)) if inner else ()
        return TFn(params, parse_type(rest[2:]))
    if text.endswith("?"):
        return TOpt(parse_type(text[:-1]))
    if text.endswith("[]"):
        return TList(parse_type(text[:-2]))
    if text.startswith("{") and text.endswith("}"):
        fields = []
        for piece in split_top(text[1:-1]):
            fname, _, ftype = piece.partition(":")
            fields.append((fname.strip(), parse_type(ftype)))
        return TRecord(tuple(fields))
    if text.endswith("]") and "[" in text:
        head, _, tail = text.partition("[")
        if head in GENERIC:
            return TApp(head, tuple(parse_type(a) for a in split_top(tail[:-1])))
    if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", text):
        raise ValueError(f"cannot parse type {text!r}")
    if len(text) == 1 and text.isupper():
        return TVar(text)
    return TName(text)


def split_top(text: str) -> list:
    """Split on commas outside brackets, so `fn(A, B) -> C, D` is two."""
    out, depth, start = [], 0, 0
    for i, ch in enumerate(text):
        depth += ch in "([{"
        depth -= ch in ")]}"
        if ch == "," and depth == 0:
            out.append(text[start:i])
            start = i + 1
    out.append(text[start:])
    return [piece.strip() for piece in out if piece.strip()]


def parse_param(text: str) -> Param:
    name, _, rest = text.partition(":")
    name = name.strip()
    optional = name.endswith("?")
    return Param(name.rstrip("?"), parse_type(rest), optional)


def parse_line(line: str) -> Sig:
    head, _, doc = line.partition("|")
    signature, _, ret = head.rpartition("->")
    recv_call, _, _ = signature.strip().rpartition(")")
    recv_name, _, params = recv_call.partition("(")
    recv, _, name = recv_name.rpartition(".")
    parsed, named_only = [], False
    for piece in split_top(params):
        if piece == "*":
            named_only = True
            continue
        param = parse_param(piece)
        parsed.append(Param(param.name, param.type, param.optional, named_only))
    return Sig(recv.strip(), name.strip(), tuple(parsed), parse_type(ret), doc.strip())


TABLE = """
T[].map(f: fn(T) -> U) -> U[]                       | each element through a function
T[].filter(keep: fn(T) -> bool) -> T[]              | the elements a test keeps
T[].reduce(f: fn(U, T) -> U, start: U) -> U         | fold the list down to one value
str[].join(separator: str) -> str                   | one string, the inverse of split
T[].tally() -> {count: num, value: T}[]             | how many of each value, commonest first, ties in first-seen order
T[].sort(*, by?: fn(T) -> K, desc?: bool) -> T[]    | stable, ascending unless desc, by a key where the elements have no order
T[].reverse() -> T[]                                | back to front
T[].first() -> T?                                   | the first element, missing when empty
T[].last() -> T?                                    | the last element, missing when empty
T[].find(match: fn(T) -> bool) -> T?                | the first element a test accepts
T[].contains(value: T) -> bool                      | whether a value is in the list
T[].index_of(value: T) -> num?                      | the first position of a value
T[].any(match: fn(T) -> bool) -> bool               | whether a test accepts at least one
T[].all(match: fn(T) -> bool) -> bool               | whether a test accepts every one
T[].count(match: fn(T) -> bool) -> num              | how many a test accepts
T[].unique(*, by?: fn(T) -> K) -> T[]               | the first of each, by a key where only part of a value identifies it
T?[].compact() -> T[]                               | the values that are there, with the type to say so
U[][].flatten() -> U[]                              | one level off a list of lists
T[].flat_map(f: fn(T) -> U[]) -> U[]                | map, then flatten the lists it returns
T[].chunk(size?: num, *, by?: fn(T) -> K) -> T[][]  | runs of a fixed size, or a fresh run wherever a key changes
T[].windows(size: num) -> T[][]                     | every run of n neighbours, overlapping, shorter lists give none
T[].pairs() -> T[][]                                | every neighbouring couple, which is windows of 2 under a plainer name
T[].stride(step: num) -> T[]                        | every nth element, counting from the first
T[].take(count: num) -> T[]                         | the first n, clamped to the length
T[].drop(count: num) -> T[]                         | all but the first n, clamped to the length
num[].sum() -> num                                  | added up, 0 when empty
T[].sum_by(key: fn(T) -> num) -> num                | a number off each element, added up, 0 when empty
T[].min() -> T?                                     | the smallest, missing when empty
T[].max() -> T?                                     | the largest, missing when empty
T[].min_by(key: fn(T) -> K) -> T?                   | the element with the smallest key, missing when empty
T[].max_by(key: fn(T) -> K) -> T?                   | the element with the largest key, missing when empty
T[].push(value: T) -> nil                           | adds to the end, in place
str.lines() -> str[]                                | split on line breaks
str.split(separator: str) -> str[]                  | split on a separator
str.chars() -> str[]                                | one string per character
str.words() -> str[]                                | split on runs of whitespace, no empties
str.lower() -> str                                  | lower case
str.upper() -> str                                  | upper case
str.title() -> str                                  | each word's first letter raised, the rest as written
str.reverse() -> str                                | back to front
str.trim() -> str                                   | without leading or trailing space
str.trim_start() -> str                             | without leading space
str.trim_end() -> str                               | without trailing space
str.starts_with(prefix: str) -> bool                | whether it opens with a prefix
str.ends_with(suffix: str) -> bool                  | whether it closes with a suffix
str.contains(part: str) -> bool                     | whether a substring is present
str.count(part: str) -> num                         | non-overlapping occurrences of a substring
str.index_of(part: str) -> num?                     | the first position of a substring
str.replace(from: str, to: str) -> str              | plain text, no patterns
str.repeat(times: num) -> str                       | the string end to end n times
str.pad_start(width: num, fill?: str) -> str        | padded on the left, the fill defaults to a space
str.pad_end(width: num, fill?: str) -> str          | padded on the right, for column alignment
str.matches(pattern: str) -> bool                   | whether a regular expression finds anything
str.search(pattern: str) -> str?                    | the first text a regular expression matches
str.find_all(pattern: str) -> str[]                 | every text a regular expression matches
str.count_matches(pattern: str) -> num              | how many times a regular expression matches
Map[K, V].get(key: K) -> V?                         | the value at a key, missing when absent
Map[K, V].has(key: K) -> bool                       | whether a key is present
Map[K, V].remove(key: K) -> bool                    | drops a key, true when there was one
Map[K, V].keys() -> K[]                             | every key, in the order they were first written
Map[K, V].values() -> V[]                           | every value, in the order of the keys
Set[T].add(item: T) -> bool                         | adds an element, true when it was not there
Set[T].has(item: T) -> bool                         | whether an element is present
Set[T].remove(item: T) -> bool                      | drops an element, true when there was one
Set[T].items() -> T[]                               | every element, in the order they were added
Table[T].rows() -> T[]                              | the table as a list of records
Table[T].push(row: T) -> nil                        | adds a row to the end, in place
Table[T].map(f: fn(T) -> U) -> Column[U]            | a column worked out from each row
Table[T].filter(keep: fn(T) -> bool) -> Table[T]    | the rows a test keeps
Table[T].with() -> Table[T]                         | a new table with columns added or replaced, each written name: column
Table[T].sort(*, by: fn(T) -> K, desc?: bool) -> Table[T] | the rows in order of a key, stable
Table[T].group_by(key: fn(T) -> K) -> Map[K, Table[T]] | a table per key, in the order the keys first appear
Table[T].take(count: num) -> Table[T]               | the first n rows, clamped to the length
Table[T].drop(count: num) -> Table[T]               | all but the first n rows, clamped to the length
Table[T].chunk(size: num) -> Table[T][]             | runs of a fixed size, the last one shorter when they do not divide
Table[T].windows(size: num) -> Table[T][]           | every run of n neighbouring rows, overlapping
Column[T].list() -> T[]                             | the values as a list
Column[T].map(f: fn(T) -> U) -> Column[U]           | each value through a function
Column[num].sum() -> num                            | added up, 0 when empty
Column[num].mean() -> num                           | the average, an error when empty
Column[num].sd() -> num                             | the sample standard deviation, an error under two values
Column[T].min() -> T?                               | the smallest, missing when empty
Column[T].max() -> T?                               | the largest, missing when empty
Column[bool].any() -> bool                          | whether at least one is true
Column[bool].all() -> bool                          | whether every one is true
Column[bool].count() -> num                         | how many are true
Stream[T].take(count: num) -> Stream[T]             | bound an endless stream to n elements
Stream[T].map(f: fn(T) -> U) -> Stream[U]           | each element through a function, lazily
Stream[T].filter(keep: fn(T) -> bool) -> Stream[T]  | the elements a test keeps, lazily
Stream[T].take_while(keep: fn(T) -> bool) -> Stream[T] | everything up to the first element a test rejects
Stream[T].drop_while(skip: fn(T) -> bool) -> Stream[T] | everything after the first element a test rejects
Stream[T].enumerate() -> Stream[{at: num, value: T}] | each element with its position, counting from zero
Stream[T].collect() -> T[]                          | pull the whole stream into a list, which is where laziness ends
Json.kind() -> str                                  | one of "null", "bool", "number", "string", "array" or "object", for a shape discovered at run time
Json.names() -> str[]                               | the names in a JSON object, in the order written
Json.at(name: str) -> Json?                         | one member of a JSON object, missing when absent
Json.items() -> Json[]                              | the elements of a JSON array, each still Json
Json.text() -> str                                  | serialised to text, ready to write or POST
Image.text() -> str                                 | the text in the picture, by OCR
Image.find(query: str) -> Region[]                  | regions matching a description, each with evidence
Image.count(query: str) -> Dist[num]                | how many, as a distribution over detector confidence
Image.describe() -> str                             | a written description, by the local model
Image.ask(question: str) -> str                     | an answer, or a record type to pull fields out
Image.pixels() -> Colour[]                          | every pixel of the view, row major
Audio.text() -> Transcript                          | the speech as a transcript
Audio.find(query: str) -> dur[]                     | the times a description matches
Audio.describe() -> str                             | a written description, by the local model
Audio.ask(question: str) -> str                     | an answer about the recording
Transcript.find(query: str) -> dur[]                | the times a description matches
Video.text() -> Transcript                          | the speech as a transcript
Video.find(query: str, *, every?: dur) -> Clip[]    | clips matching a description, sampled every n
Video.frames(*, every?: dur) -> Image[]             | one still per interval
Video.describe() -> str                             | a written description, by the local model
Video.ask(question: str) -> str                     | an answer about the video
Socket.send(text: str) -> nil                       | sends exactly its text, framing is yours
Socket.send_raw(bytes: num[]) -> nil                | sends numbers 0 to 255 verbatim
Socket.read(count: num) -> str                      | exactly n bytes
Socket.read_raw(count: num) -> num[]                | n bytes as numbers
Socket.read_line() -> str?                          | one line, missing at the far end's close
Socket.read_all() -> str                            | everything until the far end closes
Socket.lines(*, idle?: dur) -> Stream[str]          | lines as they arrive, stopping after a quiet spell
Socket.close() -> nil                               | ends the conversation
"""

SIGNATURES = {}
for _line in TABLE.strip().splitlines():
    _sig = parse_line(_line)
    SIGNATURES[(_sig.key, _sig.name)] = _sig


def for_receiver(recv: str) -> dict:
    return {name: sig for (r, name), sig in SIGNATURES.items() if r == recv}


def by_name(name: str) -> list:
    """Every meaning of a bare method name. `count` reads three ways, so a
    lookup with no receiver to hand has to show all of them."""
    return [sig for (_, n), sig in SIGNATURES.items() if n == name]
