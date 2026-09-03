"""`monty setup`. Provisions the media worker venv next to the binary."""

import shutil
import subprocess
import sys
from pathlib import Path

from .providers.openai_compat import VLM_PROBES, reachable
from .providers.remote import runtime_dir, worker_available

# The same list as the media extra in pyproject.toml, kept here because a
# frozen binary ships without that file. tests/test_packaging.py holds the
# two together.
RUNTIME_PYPROJECT = """\
[project]
name = "monty-runtime"
version = "0.1.0"
requires-python = ">=3.12"
dependencies = [
    "pillow>=10",
    "ocrmac>=1.0",
    "open_clip_torch>=2.24",
    "torch>=2.2",
    "ultralytics>=8.2",
    "clip @ git+https://github.com/ultralytics/CLIP.git",
    "mlx-whisper>=0.4; platform_machine == 'arm64'",
]

[tool.uv]
package = false
"""


def _worker_source() -> Path:
    if getattr(sys, "frozen", False):
        return Path(sys._MEIPASS) / "worker.py"
    return Path(__file__).parent / "providers" / "worker.py"


def _check(label: str, ok: bool, fix: str):
    mark = "ok" if ok else "MISSING"
    line = f"  {label:<14} {mark}"
    if not ok:
        line += f"   fix: {fix}"
    print(line)
    return ok


def main() -> int:
    uv = shutil.which("uv")
    if uv is None:
        print("monty setup needs uv to build the worker venv.")
        print("install it: curl -LsSf https://astral.sh/uv/install.sh | sh")
        return 1

    d = runtime_dir()
    d.mkdir(parents=True, exist_ok=True)
    (d / "pyproject.toml").write_text(RUNTIME_PYPROJECT)
    shutil.copy(_worker_source(), d / "worker.py")

    print(f"building the media runtime in {d}")
    print("(first run downloads torch and friends, a few hundred MB)")
    result = subprocess.run([uv, "sync"], cwd=d, check=False)
    if result.returncode != 0:
        print("uv sync failed, see the output above")
        return 1

    print("\nstatus")
    _check("worker venv", worker_available(), "monty setup")
    _check("ffmpeg", shutil.which("ffmpeg") is not None, "brew install ffmpeg")
    _check(
        "vlm server",
        any(reachable(url) for url in VLM_PROBES),
        "llama-server, LM Studio or ollama, or set MONTY_VLM_URL",
    )
    print('\nmodel weights download on first use. try: monty repl, then image("x.jpg").text()')
    return 0
