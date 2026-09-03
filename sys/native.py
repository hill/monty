import hashlib
import os
import shutil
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


def exists(path):
    return Path(str(path)).expanduser().exists()


def mkdir(path):
    Path(str(path)).expanduser().mkdir(parents=True, exist_ok=True)


def _relocate(source, dest, verb):
    """The shared guard. Writing replaces because the caller authored the
    content, and relocating does not, because the file under the
    destination is a different file that nobody named."""
    src = Path(str(source)).expanduser()
    target = Path(str(dest)).expanduser()
    if not src.exists():
        raise MontyError(f"cannot {verb} {source}, it is not there")
    if target.exists():
        raise MontyError(f"cannot {verb} onto {dest}, something is already there")
    target.parent.mkdir(parents=True, exist_ok=True)
    return src, target


def move(source, dest):
    src, target = _relocate(source, dest, "move")
    shutil.move(str(src), str(target))


def copy(source, dest):
    src, target = _relocate(source, dest, "copy")
    if src.is_dir():
        shutil.copytree(str(src), str(target))
    else:
        shutil.copy2(str(src), str(target))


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


def _digest(algorithm: str):
    """A digest of the text's UTF-8 bytes. monty has no bytes type, so the
    encoding is fixed here rather than left to the caller."""
    def digest(text):
        return hashlib.new(algorithm, str(text).encode()).hexdigest()

    return digest


md5 = _digest("md5")
sha1 = _digest("sha1")
sha256 = _digest("sha256")
