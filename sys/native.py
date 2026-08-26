import os
import subprocess
from pathlib import Path

from monty.errors import MontyError
from monty.values import MISSING


def env(name):
    value = os.environ.get(str(name))
    return MISSING if value is None else value


def cwd():
    return os.getcwd()


def write(path, text):
    target = Path(str(path)).expanduser()
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(str(text))


def random(n):
    return [float(b) for b in os.urandom(int(n))]


def sh(command):
    try:
        done = subprocess.run(
            str(command), shell=True, capture_output=True, text=True, timeout=120, check=False
        )
    except subprocess.TimeoutExpired:
        raise MontyError(f"sh timed out after 120s: {command}") from None
    return {"out": done.stdout, "err": done.stderr, "code": float(done.returncode)}
