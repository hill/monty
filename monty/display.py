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


# How many distinct values a numeric distribution may take before it is
# presented as bins rather than one entry per value.
DISCRETE_LIMIT = 20
BINS = 20


def _boolean_values(distribution: D.Dist) -> list:
    probability = D.prob(distribution)
    return [
        {"value": False, "probability": 1 - probability},
        {"value": True, "probability": probability},
    ]


def _numeric_summary(distribution: D.Dist, numeric: list, weights: list) -> dict:
    return {
        "mean": D.mean(distribution),
        "sd": D.sd(distribution),
        "min": min(numeric),
        "max": max(numeric),
        "quantiles": {
            f"{p}": _quantile(numeric, weights, p)
            for p in (0.05, 0.25, 0.5, 0.75, 0.95)
        },
    }


def _discrete_values(numeric: list, weights: list, total: float) -> list:
    mass: dict = {}
    for value, weight in zip(numeric, weights):
        mass[value] = mass.get(value, 0.0) + weight
    return [
        {
            "value": int(value) if value.is_integer() else value,
            "probability": mass[value] / total,
        }
        for value in sorted(mass)
    ]


def _continuous_bins(
    distribution: D.Dist, numeric: list, weights: list, total: float
) -> list:
    low, high = D.support(distribution)
    width = (high - low) / BINS or 1.0
    counts = [0.0] * BINS
    for value, weight in zip(numeric, weights):
        counts[min(BINS - 1, max(0, int((value - low) / width)))] += weight
    return [
        {
            "start": low + index * width,
            "end": low + (index + 1) * width,
            "probability": count / total,
        }
        for index, count in enumerate(counts)
    ]


def _categorical_values(samples: list, weights: list, total: float) -> list:
    counts: dict = {}
    for value, weight in zip(samples, weights):
        label = pretty(value)
        counts[label] = counts.get(label, 0.0) + weight
    return [
        {"value": value, "probability": count / total}
        for value, count in sorted(counts.items())
    ]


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
        return {**base, "domain": "boolean", "values": _boolean_values(distribution)}
    if not distribution.is_numeric():
        return {
            **base,
            "domain": "categorical",
            "values": _categorical_values(samples, weights, total),
        }
    numeric = [float(value) for value in samples]
    summary = _numeric_summary(distribution, numeric, weights)
    if len(set(numeric)) <= DISCRETE_LIMIT:
        return {
            **base,
            "domain": "discrete",
            "summary": summary,
            "values": _discrete_values(numeric, weights, total),
        }
    return {
        **base,
        "domain": "continuous",
        "summary": summary,
        "bins": _continuous_bins(distribution, numeric, weights, total),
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
    if all(isinstance(item, M.Colour) for item in items):
        return {
            "application/vnd.monty.colours+json": {
                "kind": "colours",
                "colours": [item.monty_repr() for item in items],
            }
        }
    return {}


def _region_view(region: M.Region) -> dict:
    return {
        "application/vnd.monty.image+json": {
            **_image_data(region),
            "regions": [_region_data(region)],
        }
    }


def _image_view(image: M.MImage) -> dict:
    return {"application/vnd.monty.image+json": _image_data(image)}


def _colour_view(colour: M.Colour) -> dict:
    return {
        "application/vnd.monty.colour+json": {
            "kind": "colour",
            "hex": colour.monty_repr(),
            "r": colour.r,
            "g": colour.g,
            "b": colour.b,
            "a": colour.a,
            "luma": round(colour.luma, 2),
        }
    }


def _audio_view(audio: M.MAudio) -> dict:
    return {
        "application/vnd.monty.audio+json": {
            "kind": "audio",
            "artifact": Artifact(audio.path),
            "start": audio.start,
            "end": audio.end,
        }
    }


def _video_view(video: M.MVideo) -> dict:
    return {
        "application/vnd.monty.video+json": {
            "kind": "video",
            "artifact": Artifact(video.path),
            "start": video.start,
            "end": video.end,
        }
    }


def _clip_view(clip: M.Clip) -> dict:
    payload = _video_view(clip)
    payload["application/vnd.monty.video+json"]["clips"] = [
        {
            "start": clip.start,
            "end": clip.end,
            "label": clip.label,
            "confidence": clip.conf,
        }
    ]
    return payload


def _transcript_view(transcript: M.Transcript) -> dict:
    return {
        "application/vnd.monty.transcript+json": {
            "kind": "transcript",
            "text": transcript.text,
            "words": transcript.words,
            "via": transcript.via,
            "artifact": Artifact(transcript.source) if transcript.source else None,
            "start": transcript.start,
            "end": transcript.end,
        }
    }


def _slider_view(slider: Slider) -> dict:
    return {
        "application/vnd.monty.input+json": {
            "kind": "slider",
            "binding": slider.binding,
            "minimum": slider.minimum,
            "maximum": slider.maximum,
            "value": float(slider),
            "default": slider.default,
            "step": slider.step,
            "label": slider.label,
        }
    }


# Looked up along the value's base classes, so a Region is presented as a
# region rather than as the image it is one of.
VIEWS = {
    M.Region: _region_view,
    M.MImage: _image_view,
    M.Colour: _colour_view,
    M.MAudio: _audio_view,
    M.Clip: _clip_view,
    M.MVideo: _video_view,
    M.Transcript: _transcript_view,
    Slider: _slider_view,
    list: _list_data,
}


def render(value) -> RenderBundle:
    """Return canonical text and any rich semantic representations for a value."""
    display_value = value
    preferred = None
    if isinstance(value, View):
        preferred = value.kind
        value = value.value

    data: dict[str, object] = {"text/plain": pretty_block(display_value)}
    # A distribution is the one shape whose payload depends on how it was
    # asked for, so it does not go through the table.
    if isinstance(value, D.Dist):
        data["application/vnd.monty.distribution+json"] = _distribution_data(value, preferred)
        return RenderBundle(data)
    for cls in type(value).__mro__:
        view = VIEWS.get(cls)
        if view is not None:
            data.update(view(value))
            break
    return RenderBundle(data)
