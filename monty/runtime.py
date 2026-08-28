import os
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

            from .media import scratch  # media asks the runtime for a provider

            out = scratch() / f"crop-{abs(hash((path, tuple(box))))}.png"
            if not out.exists():
                with PILImage.open(path) as im:
                    im.crop(tuple(int(v) for v in box)).save(out)
            return str(out)
        from .providers.remote import WorkerProvider, worker_available

        if worker_available():
            return WorkerProvider(base.OCR).crop(path, box)
        raise base.missing_dep("pillow")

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


_runtime: Runtime | None = None


def runtime() -> Runtime:
    global _runtime
    if _runtime is None:
        _runtime = Runtime()
    return _runtime


def set_runtime(rt: Runtime):
    global _runtime
    _runtime = rt
