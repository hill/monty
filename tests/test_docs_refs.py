"""A doc that names a source line names a line that exists.

The website turns `monty/x.py:N-M` into a link pinned to a commit, so a
range that has drifted past the end of a file is a broken link on the
page and a lie in the repo.
"""

import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
REF = re.compile(r"`(monty/[a-z_/]+\.py):(\d+)(?:-(\d+))?`")


def references():
    for page in sorted(ROOT.glob("docs/**/*.md")):
        for number, line in enumerate(page.read_text().splitlines(), 1):
            for m in REF.finditer(line):
                yield page.relative_to(ROOT), number, m.group(1), int(m.group(2)), int(m.group(3) or m.group(2))


@pytest.mark.parametrize("page,line,path,start,end", list(references()), ids=lambda v: str(v))
def test_a_source_reference_points_inside_its_file(page, line, path, start, end):
    target = ROOT / path
    assert target.exists(), f"{page}:{line} names {path}, which does not exist"
    length = len(target.read_text().splitlines())
    assert start <= end <= length, f"{page}:{line} names {path}:{start}-{end}, and the file has {length} lines"
