"""The interpreter the browser playground unpacks.

Not a wheel. `modules.search_path` ends at the directory above the monty
package, so laying the tarball out the way the checkout is laid out means
`use "sys"` resolves in the browser by exactly the same mechanism it resolves
on disk — no special case, nothing to keep in sync.

    uv run python scripts/build_runtime.py www/public/monty-runtime.tar.gz
"""

import shutil
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Laid out at /opt/monty in the browser, which becomes the last entry on the
# search path — so these resolve as bundled packages.
PACKAGES = ["sys", "web", "math", "chroma", "robot"]
FIXTURES = ["bus.jpg", "note.png", "orders.json"]

SKIP = {"__pycache__", ".pytest_cache", ".ruff_cache"}


def main(out: str) -> int:
    target = Path(out)
    target.parent.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp) / "monty-runtime"
        stage.mkdir()

        shutil.copytree(
            ROOT / "monty", stage / "monty",
            ignore=shutil.ignore_patterns(*SKIP, "*.pyc"),
        )
        for name in PACKAGES:
            shutil.copytree(
                ROOT / name, stage / name,
                ignore=shutil.ignore_patterns(*SKIP, "*.pyc"),
            )

        examples = stage / "examples"
        examples.mkdir()
        for path in sorted((ROOT / "examples").glob("*.mt")):
            shutil.copy2(path, examples / path.name)
        for name in FIXTURES:
            source = ROOT / "examples" / name
            if source.exists():
                shutil.copy2(source, examples / name)

        with tarfile.open(target, "w:gz") as tar:
            for entry in sorted(stage.iterdir()):
                tar.add(entry, arcname=entry.name)

    size = target.stat().st_size
    print(f"wrote {target} ({size / 1024:.0f} KB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(
        main(sys.argv[1] if len(sys.argv) > 1 else "www/public/monty-runtime.tar.gz")
    )
