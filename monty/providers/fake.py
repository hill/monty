import hashlib
from pathlib import Path

from .base import Provider


def _vec(text: str) -> list:
    h = hashlib.sha256(text.encode()).digest()
    return [b / 255.0 - 0.5 for b in h[:16]]


class FakeProvider(Provider):
    """Deterministic stand-in for every capability. Enabled by MONTY_FAKE=1."""

    name = "fake"
    model_id = "fake-1"
    calibrated_confidence = True

    def ocr(self, path):
        stem = Path(path).stem
        return {"text": f"text of {stem}", "words": []}

    def detect(self, path, query):
        if query == "nothing":
            return []
        return [
            {"box": [10, 20, 110, 220], "conf": 0.9, "label": query},
            {"box": [200, 40, 320, 260], "conf": 0.6, "label": query},
        ]

    def embed_text(self, text):
        return _vec(text.lower())

    def embed_image(self, path):
        return _vec(Path(path).stem)

    def describe(self, paths):
        return f"a fake description of {len(paths)} image(s)"

    def ask(self, paths, question, schema=None):
        if schema is not None:
            return {
                field: self._fill(spec, field)
                for field, spec in schema["properties"].items()
            }
        return f"fake answer to: {question}"

    def _fill(self, spec, field):
        if "enum" in spec:
            return spec["enum"][0]
        if "const" in spec:
            return spec["const"]
        kind = spec.get("type")
        if kind == "number":
            if "exclusiveMinimum" in spec:
                return spec["exclusiveMinimum"] + 1.0
            return max(spec.get("minimum", 42.0), 42.0)
        if kind == "boolean":
            return True
        if kind == "object":
            return {f: self._fill(s, f) for f, s in spec["properties"].items()}
        if kind == "array":
            return [self._fill(spec["items"], field)]
        return f"fake {field}"

    def transcribe(self, path):
        words = ["hello", "world", "the", "budget", "is", "fine"]
        return {
            "text": " ".join(words),
            "words": [
                {"word": w, "start": float(i), "end": float(i) + 0.8}
                for i, w in enumerate(words)
            ],
        }
