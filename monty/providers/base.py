import json
import os

from ..errors import MontyError

# Capability names. Each maps to one provider slot in the runtime.
OCR = "ocr"
EMBED = "embed"
DETECT = "detect"
VLM = "vlm"
TRANSCRIBE = "transcribe"


def model_ids() -> dict:
    """What identifies the weights behind each heavy capability. These go
    into cache keys, so the in-process provider and the worker that stands
    in for it have to name a model the same way."""
    return {
        OCR: "apple-vision-ocr-1",
        EMBED: "open_clip/{}/{}".format(
            os.environ.get("MONTY_CLIP_MODEL", "MobileCLIP-S2"),
            os.environ.get("MONTY_CLIP_WEIGHTS", "datacompdr"),
        ),
        DETECT: "yolo-world/{}".format(
            os.environ.get("MONTY_YOLO_MODEL", "yolov8s-worldv2.pt")
        ),
        TRANSCRIBE: "mlx-whisper/{}".format(
            os.environ.get("MONTY_WHISPER_MODEL", "mlx-community/whisper-large-v3-turbo")
        ),
    }


class Provider:
    """One model behind one capability.

    Subclasses set model_id (used in cache keys, so bump it when the
    underlying weights change) and implement the methods for their
    capability:

      ocr(path)                  -> {"text": str, "words": [{"text", "conf", "box"}]}
      embed_text(text)           -> list[float]
      embed_image(path)          -> list[float]
      detect(path, query)        -> [{"box": [x1, y1, x2, y2], "conf": float, "label": str}]
      describe(paths)            -> str
      ask(paths, question, schema=None) -> str | dict
      transcribe(path)           -> {"text": str, "words": [{"word", "start", "end"}]}

    Boxes are in pixel coordinates of the input image.
    """

    name = "provider"
    model_id = "unknown"
    # `count` and `in` read a detection's confidence as a probability,
    # which only a calibrated detector can promise. YOLO does not, so
    # the fake provider is the only one that sets this today.
    calibrated_confidence = False


class VLMProvider(Provider):
    """A vision-language model reached by one chat call. A subclass gives
    __init__ and _chat(prompt, paths, schema=None) -> str, and gets the two
    operations monty asks for."""

    def _chat(self, prompt: str, paths: list, schema=None) -> str:
        raise NotImplementedError

    def describe(self, paths):
        prompt = "Describe this image in two sentences." if len(paths) == 1 else (
            "These are frames sampled from one video, in order. "
            "Describe what happens in two sentences."
        )
        return self._chat(prompt, paths).strip()

    def ask(self, paths, question, schema=None):
        if schema is None:
            return self._chat(question, paths).strip()
        prompt = question or (
            "Extract the requested fields from the image. "
            "Answer with JSON matching the schema."
        )
        raw = self._chat(prompt, paths, schema=schema)
        try:
            return json.loads(raw)
        except json.JSONDecodeError:
            raise MontyError(f"the model returned invalid JSON: {raw[:120]}") from None


def missing_dep(package: str, extra: str = "media") -> MontyError:
    import sys

    hint = "monty setup" if getattr(sys, "frozen", False) else f"uv sync --extra {extra}"
    return MontyError(
        f"the python package {package!r} is not installed",
        hint=hint,
    )
