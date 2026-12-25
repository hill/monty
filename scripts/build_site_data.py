"""Everything the website reads out of the monty source tree.

The output is committed, so a changed doc comment shows up as a reviewable
diff and CI can fail when the two fall out of step.

    uv run python scripts/build_site_data.py www/src/data
"""

import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from dataclasses import asdict

from monty import docs

ROOT = Path(__file__).resolve().parent.parent

# The packages that ship in this repo. A community index would extend this.
BUNDLED = ["sys", "web", "math", "chroma", "robot"]



def haystack(pkg: dict) -> str:
    """What the client-side search matches on: the name, the summary and
    every public name, so a query for "markdown" finds the web package."""
    words = [pkg["name"], pkg["summary"]]
    words += [e["name"] for e in pkg["entries"]]
    words += [(e["doc"] or "").split("\n")[0] for e in pkg["entries"]]
    return " ".join(words).lower()


def main(out_dir: str) -> int:
    out = Path(out_dir)
    (out / "packages").mkdir(parents=True, exist_ok=True)

    index = []
    for spec in BUNDLED:
        pkg = docs.to_json(docs.package(spec, ROOT / "-"))
        pkg["path"] = str(Path(pkg["path"]).relative_to(ROOT))
        (out / "packages" / f"{spec}.json").write_text(json.dumps(pkg, indent=2) + "\n")

        documented = sum(1 for e in pkg["entries"] if e["doc"])
        kinds: dict = {}
        for e in pkg["entries"]:
            kinds[e["kind"]] = kinds.get(e["kind"], 0) + 1
        lines = sum(
            len((ROOT / pkg["path"] / f).read_text().splitlines()) for f in pkg["files"]
        )
        index.append({
            "name": pkg["name"],
            "summary": pkg["summary"],
            "path": pkg["path"],
            "files": pkg["files"],
            "lines": lines,
            "native": pkg["native"],
            "uses": pkg["uses"],
            "kinds": kinds,
            "exports": len(pkg["entries"]),
            "documented": documented,
            "doctests": sum(len(e["doctests"]) for e in pkg["entries"]),
            "bundled": True,
            "haystack": haystack(pkg),
        })
        print(f"  {spec}: {len(pkg['entries'])} public names, {documented} documented")

    # The builtin reference, grouped by the `# ---- section ----` banners in
    # monty/builtins.mt so the page keeps the order the file argues for.
    text = (ROOT / "monty" / "builtins.mt").read_text()
    groups, current = [], None
    for line in text.splitlines():
        marker = re.match(r"^# ----+ (.+?) -+$", line.strip())
        if marker:
            current = {"title": marker.group(1).strip(), "names": []}
            groups.append(current)
        elif current is not None:
            decl = re.match(r"^native fn (\w+)", line)
            if decl:
                current["names"].append(decl.group(1))
    builtins = {
        "groups": [g for g in groups if g["names"]],
        "entries": [asdict(e) for e in docs.entries(text, file="builtins.mt")],
    }
    (out / "builtins.json").write_text(json.dumps(builtins, indent=2) + "\n")
    print(f"  builtins: {len(builtins['entries'])} names in {len(builtins['groups'])} groups")

    (out / "registry.json").write_text(json.dumps({"packages": index}, indent=2) + "\n")
    from site_hovers import TYPE_PAGES  # beside this script, and only the site needs it

    types = {name: {"href": href, "hint": f"{name}\n{what}"} for name, (href, what) in TYPE_PAGES.items()}
    (out / "types.json").write_text(json.dumps(types, indent=2) + "\n")
    # No commit here. It would make this file dirty on every commit, so the
    # site reads it at build time instead (www/src/lib/commit.mjs).
    (out / "meta.json").write_text(
        json.dumps({"packages": len(index)}, indent=2) + "\n"
    )
    print(f"wrote {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1] if len(sys.argv) > 1 else "www/src/data"))
