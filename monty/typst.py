"""Mathematics in a text cell, set by Typst.

A text cell writes `$x^2$` inline or `$$ ... $$` on its own line, and the
installed `typst` compiles each to an SVG the page and the export embed.
Without `typst` on the path the source stays as written, which is what a
reader without the tool sees anyway.
"""

import hashlib
import re
import shutil
import subprocess
from functools import cache

from .media import scratch

MATH = re.compile(r"\$\$([^$]+)\$\$|\$([^$\n]+)\$")


def available() -> bool:
    return shutil.which("typst") is not None


def spans(text: str) -> list[tuple[str, bool]]:
    """Every maths span in a text, with whether it stands on its own."""
    found = []
    for match in MATH.finditer(text):
        if match.group(1) is not None:
            found.append((match.group(1).strip(), True))
        else:
            found.append((match.group(2).strip(), False))
    return found


@cache
def svg(expression: str, display: bool) -> str | None:
    """The SVG for one expression, or None when typst is missing or the
    expression does not compile. Cached on disk by content, so the same
    formula in ten notebooks costs one run."""
    if not available():
        return None
    key = hashlib.sha256(f"{display}\0{expression}".encode()).hexdigest()[:20]
    out = scratch() / f"typst-{key}.svg"
    if out.exists():
        return out.read_text()
    body = f"$ {expression} $" if display else f"${expression}$"
    document = (
        "#set page(width: auto, height: auto, margin: 2pt, fill: none)\n"
        "#set text(size: 17pt, font: (\"Libertinus Serif\", \"New Computer Modern\"))\n"
        f"{body}\n"
    )
    try:
        result = subprocess.run(
            ["typst", "compile", "-", "-", "--format", "svg"],
            input=document.encode(),
            capture_output=True,
            timeout=20,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if result.returncode != 0:
        return None
    out.write_bytes(result.stdout)
    return result.stdout.decode()


def render_all(text: str) -> dict:
    """Every maths span in a text against its SVG, for the cell payload.
    A span typst refused is left out, and the page shows its source."""
    rendered = {}
    for expression, display in spans(text):
        key = ("$$" if display else "$") + expression
        image = svg(expression, display)
        if image is not None:
            rendered[key] = image
    return rendered
