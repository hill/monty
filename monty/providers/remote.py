"""Stubs that serve heavy capabilities from the `monty setup` worker venv."""

import json
import os
import subprocess
import threading
from pathlib import Path
from typing import ClassVar

from ..errors import MontyError
from .base import Provider, model_ids


def runtime_dir() -> Path:
    if "MONTY_RUNTIME" in os.environ:
        return Path(os.environ["MONTY_RUNTIME"])
    data = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share"))
    return data / "monty" / "runtime"


def worker_available() -> bool:
    d = runtime_dir()
    return (d / ".venv" / "bin" / "python").exists() and (d / "worker.py").exists()


class WorkerClient:
    """One persistent worker subprocess per session, JSON-lines on stdio."""

    _instance = None

    @classmethod
    def shared(cls) -> "WorkerClient":
        if cls._instance is None:
            cls._instance = cls()
        return cls._instance

    def __init__(self):
        d = runtime_dir()
        self._lock = threading.Lock()
        self.proc = subprocess.Popen(
            [str(d / ".venv" / "bin" / "python"), str(d / "worker.py")],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        self._next_id = 0
        self.request("hello")  # the venv answers before any model is asked for

    def request(self, op: str, **params):
        with self._lock:
            self._next_id += 1
            request_id = self._next_id
            payload = {"id": request_id, "op": op, **params}
            try:
                self.proc.stdin.write(json.dumps(payload) + "\n")
                self.proc.stdin.flush()
                line = self.proc.stdout.readline()
            except (BrokenPipeError, OSError):
                line = ""
            if not line:
                raise MontyError(
                    "the media worker died",
                    hint="monty setup   (rebuilds the worker venv)",
                )
            try:
                reply = json.loads(line)
            except (TypeError, ValueError):
                raise MontyError("the media worker sent an invalid reply") from None
            if reply.get("id") != request_id:
                raise MontyError("the media worker replied to the wrong request")
            if "error" in reply:
                raise MontyError(f"media worker: {reply['error']}")
            return reply["result"]


class WorkerProvider(Provider):
    """Serves one capability through the shared worker."""

    NAMES: ClassVar[dict] = {
        "ocr": "apple-vision",
        "embed": "mobileclip",
        "detect": "yolo-world",
        "transcribe": "whisper",
    }

    def __init__(self, capability: str):
        self.name = self.NAMES.get(capability, capability)
        self.client = WorkerClient.shared()
        # The worker loads the model the environment names, and so does the
        # in-process provider, so one table answers for both.
        self.model_id = model_ids().get(capability, f"worker-{capability}")

    def ocr(self, path):
        return self.client.request("ocr", path=path)

    def embed_text(self, text):
        return self.client.request("embed_text", text=text)

    def embed_image(self, path):
        return self.client.request("embed_image", path=path)

    def detect(self, path, query):
        return self.client.request("detect", path=path, query=query)

    def transcribe(self, path):
        return self.client.request("transcribe", path=path)
