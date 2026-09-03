import os
from collections import OrderedDict
from pathlib import Path
from typing import ClassVar

from .cache import Cache, content_hash
from .errors import MontyError
from .providers import base


class Runtime:
    """Owns the provider registry and the result cache."""

    def __init__(self, cache: Cache | None = None):
        self.cache = cache or Cache()
        self._providers: dict[str, base.Provider] = {}
        self._events: list[dict[str, str]] = []
        # Decoded buffers, newest last. Keyed by the file's stamp so a file
        # rewritten under a watching program decodes again.
        self._pixels: OrderedDict = OrderedDict()
        self._held = 0
        self._sizes: dict = {}

    def set_provider(self, capability: str, provider: base.Provider):
        self._providers[capability] = provider

    def provider(self, capability: str) -> base.Provider:
        if capability not in self._providers:
            self._providers[capability] = self._default(capability)
        return self._providers[capability]

    # The module whose importability decides direct vs worker per capability.
    _DIRECT_DEPS: ClassVar[dict] = {
        base.OCR: "ocrmac",
        base.EMBED: "open_clip",
        base.DETECT: "ultralytics",
        base.TRANSCRIBE: "mlx_whisper",
    }

    def _default(self, capability: str) -> base.Provider:
        if os.environ.get("MONTY_FAKE"):
            from .providers.fake import FakeProvider

            return FakeProvider()
        if capability == base.VLM:
            from .providers.openai_compat import default_vlm

            return default_vlm()
        if capability not in self._DIRECT_DEPS:
            raise MontyError(f"no provider for capability {capability!r}")
        if not self._has_module(self._DIRECT_DEPS[capability]):
            from .providers.remote import WorkerProvider, worker_available

            if worker_available():
                return WorkerProvider(capability)
        if capability == base.OCR:
            from .providers.ocr import VisionOCR

            return VisionOCR()
        if capability == base.EMBED:
            from .providers.clip import ClipEmbedder

            return ClipEmbedder()
        if capability == base.DETECT:
            from .providers.yolo import YoloWorldDetector

            return YoloWorldDetector()
        from .providers.whisper import WhisperTranscriber

        return WhisperTranscriber()

    @staticmethod
    def _has_module(name: str) -> bool:
        import importlib.util

        try:
            return importlib.util.find_spec(name) is not None
        except (ImportError, ValueError):
            return False

    def crop(self, path: str, box: tuple) -> str:
        """Render a crop to a file, in-process with PIL or via the worker."""
        if self._has_module("PIL"):
            from PIL import Image as PILImage

            from .media import _scratch_name, scratch  # media asks the runtime for a provider

            out = scratch() / (
                _scratch_name("crop", content_hash(path), tuple(box)) + ".png"
            )
            if not out.exists():
                with PILImage.open(path) as im:
                    im.crop(tuple(int(v) for v in box)).save(out)
            return str(out)
        from .providers.remote import WorkerProvider, worker_available

        if worker_available():
            return WorkerProvider(base.OCR).crop(path, box)
        raise base.missing_dep("pillow")

    # A decoded 4K frame is 33MB, so the buffer cache is bounded by bytes
    # rather than by entries and evicts the oldest.
    PIXEL_BUDGET: ClassVar[int] = 256 * 1024 * 1024

    def size(self, path: str) -> tuple:
        """The extent in pixels, read from the header. Pillow does not
        decode a row for this, which is what lets img.width be an attribute
        rather than a method."""
        stamp = _stamp(path)
        if stamp not in self._sizes:
            if self._has_module("PIL"):
                from PIL import Image as PILImage

                with PILImage.open(path) as im:
                    self._sizes[stamp] = (int(im.width), int(im.height))
            else:
                answer = self._ask_worker("size", path, None)
                self._sizes[stamp] = (int(answer["width"]), int(answer["height"]))
        return self._sizes[stamp]

    def pixels(self, path: str, box: tuple | None = None) -> tuple:
        """Raw RGBA for a view, as (width, height, bytes).

        One door, so no part of monty parses an image format. Pillow decodes
        in process; without it the worker crops first and writes the buffer
        out, so only the requested view crosses the pipe.
        """
        key = (_stamp(path), tuple(box) if box else None)
        if key in self._pixels:
            self._pixels.move_to_end(key)
            return self._pixels[key]
        if self._has_module("PIL"):
            from PIL import Image as PILImage

            with PILImage.open(path) as im:
                view = im.convert("RGBA")
                if box:
                    view = view.crop(tuple(int(v) for v in box))
                result = (view.width, view.height, view.tobytes())
        else:
            answer = self._ask_worker("pixels", path, box)
            result = (
                int(answer["width"]),
                int(answer["height"]),
                Path(answer["path"]).read_bytes(),
            )
        self._keep(key, result)
        return result

    def _keep(self, key, result):
        self._pixels[key] = result
        self._held += len(result[2])
        while self._held > self.PIXEL_BUDGET and len(self._pixels) > 1:
            _, old = self._pixels.popitem(last=False)
            self._held -= len(old[2])

    def _ask_worker(self, op: str, path: str, box):
        from .providers.remote import WorkerClient, worker_available

        if not worker_available():
            raise base.missing_dep("pillow")
        params = {"path": path}
        if box is not None:
            params["box"] = [int(v) for v in box]
        return WorkerClient.shared().request(op, **params)

    def cached(self, capability: str, op: str, path: str, request, compute):
        """Run compute() unless an identical call is already materialised."""
        provider = self.provider(capability)
        chash = content_hash(path)
        hit = self.cache.get(provider.model_id, op, chash, request)
        if hit is not None:
            self._events.append(
                {
                    "operation": op,
                    "provider": provider.model_id,
                    "input": chash[:12],
                    "status": "cached",
                }
            )
            return hit
        result = compute(provider)
        self.cache.put(provider.model_id, op, chash, request, result)
        self._events.append(
            {
                "operation": op,
                "provider": provider.model_id,
                "input": chash[:12],
                "status": "computed",
            }
        )
        return result

    def take_events(self) -> list[dict[str, str]]:
        events, self._events = self._events, []
        return events


def _stamp(path: str) -> tuple:
    """What identifies a file's current contents cheaply. Hashing would read
    the whole file, and this cache exists to avoid reading it."""
    info = os.stat(path)
    return (str(path), info.st_mtime_ns, info.st_size)


_runtime: Runtime | None = None


def runtime() -> Runtime:
    global _runtime
    if _runtime is None:
        _runtime = Runtime()
    return _runtime


def set_runtime(rt: Runtime):
    global _runtime
    _runtime = rt
