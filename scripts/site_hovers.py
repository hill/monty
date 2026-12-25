"""Type hints for the code the website shows.

The site's build hands one program in on stdin and gets back, for every
identifier the checker knows, its type and the page that explains it. The
page wraps each one so a reader can hover a name and see what it is, and
follow it to the docs. With `--types` the script prints the map from a
type's name to its page instead, for the inline code in prose.

    echo '{"source": "let x = 3"}' | uv run python scripts/site_hovers.py
"""

import json
import re
import sys
from pathlib import Path

from monty import analysis, docs
from monty import types as T
from monty.parser import parse
from monty.signatures import SIGNATURES
from monty.types import pretty_type

BUILTIN_SOURCE = Path(__file__).resolve().parent.parent / "monty" / "builtins.mt"

# The page that explains each kind of value, and one line on what it is.
TYPE_PAGES = {
    "num": ("/docs/values#numbers", "The one numeric type. There is no separate integer."),
    "str": ("/docs/values#text", "Text."),
    "bool": ("/docs/control-flow", "true or false."),
    "dur": ("/docs/values#durations", "A duration, written 10s or 2m."),
    "nil": ("/docs/functions", "The value of a function that returns nothing."),
    "missing": ("/docs/values#absence", "The absent value an optional can hold."),
    "Json": ("/docs/types#reading-untyped-data", "Untyped data, read with `as T` into a type."),
    "Image": ("/docs/media", "A picture, with spatial extent. Slicing gives a view."),
    "Region": ("/docs/media#searching-a-picture", "A view of an image that knows where it came from."),
    "Audio": ("/docs/media#audio-and-video-have-a-timeline", "A recording, with temporal extent."),
    "Video": ("/docs/media#audio-and-video-have-a-timeline", "Frames on a timeline."),
    "Clip": ("/docs/media#audio-and-video-have-a-timeline", "A slice of audio or video that keeps its offset."),
    "Transcript": ("/docs/media#audio-and-video-have-a-timeline", "The words in a recording, with their times."),
    "Colour": ("/docs/pixels#colour", "Four encoded sRGB channels."),
    "Dist": ("/docs/distributions", "A distribution, carried as samples. Arithmetic lifts over it."),
    "Stream": ("/docs/builtins#Stream", "A lazy sequence, pulled one element at a time."),
    "Map": ("/docs/builtins#Map", "Keys to values."),
    "Set": ("/docs/builtins#Set", "Distinct values."),
    "Table": ("/docs/tables", "Rows of one record type, stored a field at a time."),
    "Column": ("/docs/tables#columns", "One field of every row. Its operators work a value at a time."),
    "list": ("/docs/values#lists", "A list, written T[]."),
    "record": ("/docs/values#records", "A record, a fixed set of named fields."),
    "optional": ("/docs/types#optionals", "A value that may be missing, written T?."),
    "fn": ("/docs/functions", "A function value."),
    "Issue": ("/docs/types#reading-untyped-data", "One reason a value did not match a type, with its field path."),
}

# Where a method's receiver is explained.
RECEIVER_PAGES = {
    "str": "/docs/values#text",
    "T[]": "/docs/values#lists",
    "Image": "/docs/media",
    "Audio": "/docs/media#audio-and-video-have-a-timeline",
    "Video": "/docs/media#audio-and-video-have-a-timeline",
    "Colour": "/docs/pixels#colour",
    "Dist": "/docs/distributions",
    "Json": "/docs/types#reading-untyped-data",
    "Map[K, V]": "/docs/builtins#Map",
    "Set[T]": "/docs/builtins#Set",
    "Table[T]": "/docs/tables",
    "Column[T]": "/docs/tables#columns",
    "Stream[T]": "/docs/builtins#Stream",
}

WORD = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
MEMBER = re.compile(r"(\w+)\s*\.\s*$")
USE = re.compile(r'^use\s+"([^"]+)"(?:\s+as\s+(\w+))?', re.MULTILINE)


def first_sentence(doc: str | None) -> str:
    """The opening sentence of a doc comment, on one line."""
    text = " ".join((doc or "").split())
    return re.split(r"(?<=[.!?])\s", text, maxsplit=1)[0] if text else ""


def builtin_hints() -> dict:
    """Every builtin's signature and opening sentence."""
    found = {}
    for entry in docs.entries(BUILTIN_SOURCE.read_text()):
        summary = first_sentence(entry.doc)
        found[entry.name] = f"{entry.signature}\n{summary}" if summary else entry.signature
    return found


BUILTINS = builtin_hints()

WRAPPERS = {
    T.ListT: "list",
    T.OptT: "optional",
    T.DistT: "Dist",
    T.StreamT: "Stream",
    T.MapT: "Map",
    T.SetT: "Set",
    T.TableT: "Table",
    T.ColumnT: "Column",
    T.FnT: "fn",
    T.RecordT: "record",
}


def page_of(t) -> str | None:
    """The page that explains a value of this type."""
    for cls, name in WRAPPERS.items():
        if isinstance(t, cls):
            return TYPE_PAGES[name][0]
    name = getattr(t, "name", None)
    return TYPE_PAGES[name][0] if name in TYPE_PAGES else None


def receiver_label(t) -> str:
    """The receiver a method dispatches on, spelled as signatures.py spells
    it. A subtype answers to its base, so a Region reads as an Image."""
    labels = {T.ListT: "T[]", T.StreamT: "Stream[T]", T.MapT: "Map[K, V]", T.SetT: "Set[T]",
              T.TableT: "Table[T]", T.ColumnT: "Column[T]", T.DistT: "Dist"}
    for cls, label in labels.items():
        if isinstance(t, cls):
            return label
    if t == T.STR:
        return "str"
    name = getattr(t, "name", "")
    if not any(recv == name for recv, _ in SIGNATURES):
        base = T.SUPERTYPE.get(t)
        if base is not None:
            return receiver_label(base)
    return name


def type_declaration(name: str, t) -> str:
    if isinstance(t, T.AliasScheme):
        name = f"{name}[{', '.join(t.tyvars)}]"
        t = t.body
    if isinstance(t, T.RecordT) and t.fields:
        lines = [f"type {name} = {{"]
        for field_name, field_type in t.fields:
            lines.append(f"  {field_name}: {pretty_type(field_type)},")
        lines.append("}")
        return "\n".join(lines)
    return f"type {name} = {pretty_type(t)}"


def doc_lines(source: str) -> dict:
    """The opening sentence of every definition's doc, by the line it is
    declared on."""
    try:
        found = docs.definitions(parse(source))
    except Exception:  # noqa: BLE001 - a program that will not parse has no docs to read
        return {}
    out = {}
    for definition in found:
        doc = first_sentence(getattr(definition.node, "doc", None))
        if doc:
            out[definition.line] = doc
    return out


def module_aliases(source: str) -> dict:
    """`use "chroma" as c` binds c to the chroma package."""
    aliases = {}
    for match in USE.finditer(source):
        spec, alias = match.group(1), match.group(2)
        aliases[alias or spec.split("/")[-1]] = spec.split("/")[-1]
    return aliases


class Program:
    """One program and what the checker found in it."""

    def __init__(self, source: str):
        self.lines = source.split("\n")
        self.aliases = module_aliases(source)
        self.summaries = doc_lines(source)
        _, result = analysis.check(source)
        self.occs = list(getattr(result, "occs", []) or [])
        self.names = getattr(result, "type_names", None)
        self.by_end = {(occ.line, occ.end): occ for occ in self.occs}

    def member_of(self, occ) -> str | None:
        """The package an occurrence is a member of, for `chroma.oklch`."""
        match = MEMBER.search(self.lines[occ.line - 1][: occ.col - 1])
        return self.aliases.get(match.group(1)) if match else None

    def occurrence(self, occ) -> tuple:
        """(hint, href) for a name the checker recorded."""
        member = self.member_of(occ)
        if occ.kind == "type":
            if occ.name in TYPE_PAGES:
                href, what = TYPE_PAGES[occ.name]
                return f"{occ.name}\n{what}", href
            hint = type_declaration(occ.name, occ.type)
            href = f"/packages/{member}#{occ.name}" if member else None
        elif occ.name in self.aliases and isinstance(occ.type, T.RecordT):
            return f"{occ.name}, a package", f"/packages/{self.aliases[occ.name]}"
        else:
            hint = f"{occ.name}: {pretty_type(occ.type, names=self.names)}"
            declared_here = occ.def_line == occ.line and occ.def_col == occ.col
            if member:
                href = f"/packages/{member}#{occ.name}"
            elif occ.name in BUILTINS and declared_here:
                href = f"/docs/builtins#{occ.name}"
            else:
                href = page_of(occ.type)
        if occ.def_line in self.summaries and occ.def_line != occ.line:
            hint += f"\n{self.summaries[occ.def_line]}"
        return hint, href

    def method(self, number: int, before: str, word: str) -> tuple | None:
        """(hint, href) for `x.word(`, from the type of x."""
        receiver = self.by_end.get((number, len(before.rstrip())))
        recv = receiver_label(receiver.type) if receiver is not None else ""
        sig = SIGNATURES.get((recv, word)) if recv else None
        if sig is None:
            return None
        doc = first_sentence(sig.doc)
        return (f"{sig.render()}\n{doc}" if doc else sig.render()), RECEIVER_PAGES.get(recv)


def hints(source: str) -> list:
    """Every hint in a program: line and columns from 0, the text, and the
    page to go to, if there is one."""
    program = Program(source)
    out = []
    covered = set()

    for occ in program.occs:
        key = (occ.line, occ.col)
        if key in covered or not (1 <= occ.line <= len(program.lines)):
            continue
        covered.add(key)
        hint, href = program.occurrence(occ)
        out.append({"line": occ.line - 1, "col": occ.col - 1, "end": occ.end - 1, "hint": hint, "href": href})

    # Builtins and methods are not bindings, so the checker records no
    # occurrence for them. They are found by name.
    for number, line in enumerate(program.lines, start=1):
        for match in WORD.finditer(line):
            word, col = match.group(), match.start() + 1
            before, after = line[: match.start()], line[match.end():]
            if (number, col) in covered or _inside_string(before):
                continue
            found = None
            if before.rstrip().endswith("."):
                found = program.method(number, before, word)
            elif word in BUILTINS and after.lstrip().startswith("("):
                found = BUILTINS[word], f"/docs/builtins#{word}"
            if found is not None:
                out.append({"line": number - 1, "col": col - 1, "end": match.end(), "hint": found[0], "href": found[1]})
                covered.add((number, col))
    out.sort(key=lambda h: (h["line"], h["col"]))
    return out


STRING = re.compile(r'"(?:[^"\\]|\\.)*"')


def _inside_string(before: str) -> bool:
    """Whether the text so far leaves a string or a comment open."""
    rest = STRING.sub('""', before)
    return rest.count('"') % 2 == 1 or "#" in rest


def main() -> None:
    if "--types" in sys.argv:
        json.dump({name: {"href": href, "hint": f"{name}\n{what}"} for name, (href, what) in TYPE_PAGES.items()}, sys.stdout)
        return
    request = json.load(sys.stdin)
    json.dump(hints(request["source"]), sys.stdout)


if __name__ == "__main__":
    main()
