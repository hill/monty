from ..errors import MontyError

# Capability names. Each maps to one provider slot in the runtime.
OCR = "ocr"
EMBED = "embed"
DETECT = "detect"
VLM = "vlm"
TRANSCRIBE = "transcribe"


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


def missing_dep(package: str, extra: str = "media") -> MontyError:
    import sys

    hint = "monty setup" if getattr(sys, "frozen", False) else f"uv sync --extra {extra}"
    return MontyError(
        f"the python package {package!r} is not installed",
        hint=hint,
    )
