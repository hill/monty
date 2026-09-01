"""Frontend-independent presentation of Monty values."""

import mimetypes
from collections.abc import Callable
from dataclasses import dataclass, field

from . import dist as D
from . import media as M
from .values import pretty, pretty_block


@dataclass(frozen=True)
class Artifact:
    """A local media file that a frontend may expose through a safe handle."""

    path: str
    media_type: str | None = None

    @property
    def mime(self) -> str:
        return self.media_type or mimetypes.guess_type(self.path)[0] or "application/octet-stream"


@dataclass
class RenderBundle:
    """Several representations of one value, keyed by MIME type."""

    data: dict[str, object]
    metadata: dict[str, object] = field(default_factory=dict)

    @property
    def text(self) -> str:
        return str(self.data["text/plain"])

    def serializable(self, artifact_url: Callable[[Artifact], str]) -> dict:
        def encode(value):
            if isinstance(value, Artifact):
                return {"url": artifact_url(value), "mime": value.mime}
            if isinstance(value, dict):
                return {key: encode(item) for key, item in value.items()}
            if isinstance(value, (list, tuple)):
                return [encode(item) for item in value]
            return value

        return {
            "data": {mime: encode(value) for mime, value in self.data.items()},
            "metadata": encode(self.metadata),
        }


@dataclass
class View:
    """An explicit choice of presentation that remains a first-class value."""

    kind: str
    value: object

    def monty_repr(self) -> str:
        if self.kind == "histogram" and isinstance(self.value, D.Dist):
            return D.hist(self.value)
        return pretty(self.value)


class Slider(float):
    """A number with a notebook-editable value and a source-controlled default."""

    def __new__(
        cls,
        minimum: float,
        maximum: float,
        *,
        value: float | None = None,
        step: float | None = None,
        label: str | None = None,
    ):
        current = minimum if value is None else value
        if maximum < minimum:
            raise ValueError("slider maximum must be at least its minimum")
        if not minimum <= current <= maximum:
            raise ValueError("slider value must be between its minimum and maximum")
        if step is not None and step <= 0:
            raise ValueError("slider step must be positive")
        obj = super().__new__(cls, current)
        obj.minimum = float(minimum)
        obj.maximum = float(maximum)
        obj.default = float(current)
        obj.step = float(step) if step is not None else None
        obj.label = label
        obj.binding = None
        return obj

    def with_value(self, value: float) -> "Slider":
        current = max(self.minimum, min(self.maximum, float(value)))
        updated = Slider(
            self.minimum,
            self.maximum,
            value=current,
            step=self.step,
            label=self.label,
        )
        updated.default = self.default
        updated.binding = self.binding
        return updated


def _quantile(samples: list[float], weights: list[float], probability: float) -> float:
    ordered = sorted(zip((float(value) for value in samples), weights))
    total = sum(weights)
    target = probability * total
    cumulative = 0.0
    for value, weight in ordered:
        cumulative += weight
        if cumulative >= target:
            return value
    return ordered[-1][0]


def _distribution_data(distribution: D.Dist, preferred: str | None = None) -> dict:
    samples = distribution.samples()
    weights = distribution.weights()
    total = sum(weights)
    base = {
        "kind": "distribution",
        "label": distribution.label,
        "via": distribution.via,
        "sample_count": len(samples),
        "effective_samples": round(D.ess(distribution)),
        "preferred": preferred,
    }
    if distribution.is_boolean():
        probability = D.prob(distribution)
        return {
            **base,
            "domain": "boolean",
            "values": [
                {"value": False, "probability": 1 - probability},
                {"value": True, "probability": probability},
            ],
        }
    if all(isinstance(value, (int, float)) and not isinstance(value, bool) for value in samples):
        numeric = [float(value) for value in samples]
        unique = sorted(set(numeric))
        summary = {
            "mean": D.mean(distribution),
            "sd": D.sd(distribution),
            "min": min(numeric),
            "max": max(numeric),
            "quantiles": {
                "0.05": _quantile(numeric, weights, 0.05),
                "0.25": _quantile(numeric, weights, 0.25),
                "0.5": _quantile(numeric, weights, 0.5),
                "0.75": _quantile(numeric, weights, 0.75),
                "0.95": _quantile(numeric, weights, 0.95),
            },
        }
        mass = {}
        for value, weight in zip(numeric, weights):
            mass[value] = mass.get(value, 0.0) + weight
        if len(unique) <= 20:
            return {
                **base,
                "domain": "discrete",
                "summary": summary,
                "values": [
                    {
                        "value": int(value) if value.is_integer() else value,
                        "probability": mass[value] / total,
                    }
                    for value in unique
                ],
            }
        low, high = D.support(distribution)
        width = (high - low) / 20 or 1.0
        counts = [0.0] * 20
        for value, weight in zip(numeric, weights):
            counts[min(19, max(0, int((value - low) / width)))] += weight
        return {
            **base,
            "domain": "continuous",
            "summary": summary,
            "bins": [
                {
                    "start": low + index * width,
                    "end": low + (index + 1) * width,
                    "probability": count / total,
                }
                for index, count in enumerate(counts)
            ],
        }
    counts = {}
    for value, weight in zip(samples, weights):
        label = pretty(value)
        counts[label] = counts.get(label, 0.0) + weight
    return {
        **base,
        "domain": "categorical",
        "values": [
            {"value": value, "probability": count / total}
            for value, count in sorted(counts.items())
        ],
    }


def _image_data(image: M.MImage) -> dict:
    return {
        "kind": "image",
        "artifact": Artifact(image.path),
        "box": list(image.box) if image.box else None,
    }


def _region_data(region: M.Region) -> dict:
    return {
        "box": list(region.box),
        "label": region.label,
        "confidence": region.conf,
        "via": region.evidence.via,
    }


def _list_data(items: list) -> dict:
    """A list of media has a presentation its elements do not: regions drawn
    on the one image they came from, clips on the one timeline, and any other
    run of images as a gallery."""
    if not items:
        return {}
    paths = {item.path for item in items if isinstance(item, M.MImage | M.Clip)}
    if len(paths) == 1 and all(isinstance(item, M.Region) for item in items):
        return {
            "application/vnd.monty.image+json": {
                "kind": "image",
                "artifact": Artifact(items[0].path),
                "box": None,
                "regions": [_region_data(item) for item in items],
            }
        }
    if len(paths) == 1 and all(isinstance(item, M.Clip) for item in items):
        return {
            "application/vnd.monty.video+json": {
                "kind": "video",
                "artifact": Artifact(items[0].path),
                "start": min(item.start for item in items),
                "end": max(item.end for item in items),
                "clips": [
                    {
                        "start": item.start,
                        "end": item.end,
                        "label": item.label,
                        "confidence": item.conf,
                    }
                    for item in items
                ],
            }
        }
    if all(isinstance(item, M.MImage) for item in items):
        return {
            "application/vnd.monty.gallery+json": {
                "kind": "gallery",
                "images": [_image_data(item) for item in items],
            }
        }
    return {}


def render(value) -> RenderBundle:
    """Return canonical text and any rich semantic representations for a value."""
    display_value = value
    preferred = None
    if isinstance(value, View):
        preferred = value.kind
        value = value.value

    data: dict[str, object] = {"text/plain": pretty_block(display_value)}
    if isinstance(value, D.Dist):
        data["application/vnd.monty.distribution+json"] = _distribution_data(value, preferred)
    elif isinstance(value, M.Region):
        data["application/vnd.monty.image+json"] = {
            **_image_data(value),
            "regions": [_region_data(value)],
        }
    elif isinstance(value, M.Colour):
        data["application/vnd.monty.colour+json"] = {
            "kind": "colour",
            "hex": value.monty_repr(),
            "r": value.r,
            "g": value.g,
            "b": value.b,
            "a": value.a,
            "luma": round(value.luma, 2),
        }
    elif isinstance(value, M.MImage):
        data["application/vnd.monty.image+json"] = _image_data(value)
    elif isinstance(value, M.MAudio):
        data["application/vnd.monty.audio+json"] = {
            "kind": "audio",
            "artifact": Artifact(value.path),
            "start": value.start,
            "end": value.end,
        }
    elif isinstance(value, M.Clip):
        data["application/vnd.monty.video+json"] = {
            "kind": "video",
            "artifact": Artifact(value.path),
            "start": value.start,
            "end": value.end,
            "clips": [
                {
                    "start": value.start,
                    "end": value.end,
                    "label": value.label,
                    "confidence": value.conf,
                }
            ],
        }
    elif isinstance(value, M.MVideo):
        data["application/vnd.monty.video+json"] = {
            "kind": "video",
            "artifact": Artifact(value.path),
            "start": value.start,
            "end": value.end,
        }
    elif isinstance(value, M.Transcript):
        data["application/vnd.monty.transcript+json"] = {
            "kind": "transcript",
            "text": value.text,
            "words": value.words,
            "via": value.via,
            "artifact": Artifact(value.source) if value.source else None,
            "start": value.start,
            "end": value.end,
        }
    elif isinstance(value, Slider):
        data["application/vnd.monty.input+json"] = {
            "kind": "slider",
            "binding": value.binding,
            "minimum": value.minimum,
            "maximum": value.maximum,
            "value": float(value),
            "default": value.default,
            "step": value.step,
            "label": value.label,
        }
    elif isinstance(value, list):
        data.update(_list_data(value))
    return RenderBundle(data)
