import json
import subprocess
import tempfile
from pathlib import Path

from . import dist as D
from .errors import MontyError
from .providers import base
from .runtime import runtime
from .values import MISSING, Duration

_scratch: Path | None = None


def scratch() -> Path:
    global _scratch
    if _scratch is None:
        _scratch = Path(tempfile.mkdtemp(prefix="monty-"))
    return _scratch


def _require_file(path: str, kind: str) -> str:
    p = Path(path).expanduser()
    if not p.exists():
        raise MontyError(f"no such {kind} file: {path}")
    return str(p)


def _cosine(a: list, b: list) -> float:
    dot = sum(x * y for x, y in zip(a, b))
    na = sum(x * x for x in a) ** 0.5
    nb = sum(x * x for x in b) ** 0.5
    return dot / (na * nb) if na and nb else 0.0


def _schema_from_record(record: dict) -> dict:
    types = {"num": "number", "str": "string", "bool": "boolean"}
    props = {}
    for field, spec in record.items():
        if not isinstance(spec, str) or spec not in types:
            raise MontyError(
                f'ask schema field {field!r} must be "num", "str" or "bool"',
                hint='img.ask({total: "num", vendor: "str"})',
            )
        props[field] = {"type": types[spec]}
    return {"type": "object", "properties": props, "required": list(props)}


def _coerce_record(raw: dict, record: dict) -> dict:
    out = {}
    for field, spec in record.items():
        v = raw.get(field)
        if v is None:
            out[field] = MISSING
        elif spec == "num":
            try:
                out[field] = float(v)
            except (TypeError, ValueError):
                out[field] = MISSING
        elif spec == "bool":
            out[field] = bool(v)
        else:
            out[field] = str(v)
    return out


class MImage:
    """An image, or a rectangular view into one when box is set."""

    def __init__(self, path: str, box: tuple | None = None):
        self.path = _require_file(path, "image")
        self.box = box

    def monty_repr(self) -> str:
        name = Path(self.path).name
        if self.box:
            x1, y1, x2, y2 = (int(v) for v in self.box)
            return f"<image {name}[{x1},{y1} {x2},{y2}]>"
        return f"<image {name}>"

    def file(self) -> str:
        if self.box is None:
            return self.path
        return runtime().crop(self.path, self.box)

    def _request(self, extra=None) -> dict:
        req = dict(extra or {})
        if self.box:
            req["box"] = [round(v, 1) for v in self.box]
        return req

    def m_text(self) -> str:
        result = runtime().cached(
            base.OCR, "ocr", self.path, self._request(),
            lambda p: p.ocr(self.file()),
        )
        return result["text"]

    def _detections(self, query: str) -> list:
        return runtime().cached(
            base.DETECT, "detect", self.path, self._request({"query": query}),
            lambda p: p.detect(self.file(), query),
        )

    def m_find(self, query: str) -> list:
        provider = runtime().provider(base.DETECT).name
        return [
            Region(self, d["box"], d["conf"], d.get("label", query), via=provider)
            for d in self._detections(query)
        ]

    def m_count(self, query: str) -> D.Dist:
        confs = [d["conf"] for d in self._detections(query)]
        via = runtime().provider(base.DETECT).name
        d = D.Dist(
            lambda r: float(sum(r.random() < c for c in confs)),
            label=f'count("{query}")',
            via=via,
        )
        return d

    def contains(self, query: str) -> D.Dist:
        confs = [d["conf"] for d in self._detections(query)]
        p = 1.0
        for c in confs:
            p *= 1.0 - c
        return D.bernoulli(1.0 - p, via=runtime().provider(base.DETECT).name)

    def m_describe(self) -> str:
        return runtime().cached(
            base.VLM, "describe", self.path, self._request(),
            lambda p: p.describe([self.file()]),
        )

    def m_ask(self, question):
        from . import types as T

        if isinstance(question, T.RecordT):
            from . import validate as V

            schema = V.json_schema(question)
            raw = runtime().cached(
                base.VLM, "ask", self.path, self._request({"schema": schema}),
                lambda p: p.ask([self.file()], None, schema=schema),
            )
            value, issues = V.convert(raw, question)
            if issues:
                lines = ["the extraction does not fit the schema"]
                lines.extend(f"  {path or '$'}: {message}" for path, message in issues)
                raise MontyError("\n".join(lines))
            return value
        if isinstance(question, dict):
            schema = _schema_from_record(question)
            raw = runtime().cached(
                base.VLM, "ask", self.path, self._request({"schema": schema}),
                lambda p: p.ask([self.file()], None, schema=schema),
            )
            return _coerce_record(raw, question)
        return runtime().cached(
            base.VLM, "ask", self.path, self._request({"q": question}),
            lambda p: p.ask([self.file()], question),
        )

    def embedding(self) -> list:
        return runtime().cached(
            base.EMBED, "embed_image", self.path, self._request(),
            lambda p: p.embed_image(self.file()),
        )

    def similarity(self, text: str) -> float:
        text_vec = runtime().provider(base.EMBED).embed_text(text)
        return _cosine(self.embedding(), text_vec)

    def index(self, key):
        if isinstance(key, Region):
            return MImage(self.path, key.box)
        raise MontyError("images are indexed with a region, like img[hits[0]]")


class Region(MImage):
    """A detected area of an image. Usable anywhere an image is."""

    def __init__(self, parent: MImage, box, conf: float, label: str, via: str):
        super().__init__(parent.path, tuple(box))
        self.conf = conf
        self.label = label
        self.evidence = D.bernoulli(conf, via=via)

    def monty_repr(self) -> str:
        x1, y1, x2, y2 = (int(v) for v in self.box)
        return f"<{self.label} {x1},{y1} {x2},{y2}> ~ {self.evidence.monty_repr()}"


class Transcript:
    """Time-indexed text. words is a list of {word, start, end}."""

    def __init__(
        self,
        text: str,
        words: list,
        via: str = "",
        source: str | None = None,
        start: float = 0.0,
        end: float | None = None,
    ):
        self.text = text.strip()
        self.words = words
        self.via = via
        self.source = source
        self.start = start
        self.end = end

    def monty_repr(self) -> str:
        preview = self.text if len(self.text) <= 80 else self.text[:77] + "..."
        return f'<transcript "{preview}" ({len(self.words)} words)>'

    def m_find(self, phrase: str) -> list:
        targets = phrase.lower().split()
        norm = [w["word"].strip(" .,!?;:\"'").lower() for w in self.words]
        hits = []
        for i in range(len(norm) - len(targets) + 1):
            if norm[i : i + len(targets)] == targets:
                hits.append(Duration(self.words[i]["start"]))
        return hits

    def contains(self, phrase: str) -> bool:
        return len(self.m_find(phrase)) > 0

    def similarity(self, text: str) -> float:
        p = runtime().provider(base.EMBED)
        return _cosine(p.embed_text(self.text), p.embed_text(text))


class MAudio:
    def __init__(self, path: str, start: float = 0.0, end: float | None = None):
        self.path = _require_file(path, "audio")
        self.start = start
        self.end = end

    def monty_repr(self) -> str:
        name = Path(self.path).name
        if self.start or self.end is not None:
            return f"<audio {name}[{self.start:g}s:{'' if self.end is None else f'{self.end:g}s'}]>"
        return f"<audio {name}>"

    def file(self) -> str:
        if not self.start and self.end is None:
            return self.path
        out = scratch() / f"cut-{abs(hash((self.path, self.start, self.end)))}.wav"
        if not out.exists():
            cmd = ["ffmpeg", "-y", "-loglevel", "error", "-i", self.path, "-ss", str(self.start)]
            if self.end is not None:
                cmd += ["-to", str(self.end)]
            cmd += [str(out)]
            _run_ffmpeg(cmd)
        return str(out)

    def transcript(self) -> Transcript:
        req = {"start": self.start, "end": self.end}
        result = runtime().cached(
            base.TRANSCRIBE, "transcribe", self.path, req,
            lambda p: p.transcribe(self.file()),
        )
        words = [
            {**w, "start": w["start"] + self.start, "end": w["end"] + self.start}
            for w in result["words"]
        ]
        return Transcript(
            result["text"],
            words,
            via=runtime().provider(base.TRANSCRIBE).name,
            source=self.path,
            start=self.start,
            end=self.end,
        )

    def m_text(self) -> Transcript:
        return self.transcript()

    def m_find(self, phrase: str) -> list:
        return self.transcript().m_find(phrase)

    def contains(self, phrase: str) -> bool:
        return self.transcript().contains(phrase)

    def similarity(self, text: str) -> float:
        return self.transcript().similarity(text)

    def m_describe(self) -> str:
        t = self.transcript()
        return runtime().provider(base.VLM).ask(
            [], f"Describe this audio from its transcript:\n{t.text}"
        )

    def m_ask(self, question: str):
        t = self.transcript()
        return runtime().provider(base.VLM).ask(
            [], f"Transcript:\n{t.text}\n\nQuestion: {question}"
        )

    def slice(self, start, stop) -> "MAudio":
        s = start.seconds if isinstance(start, Duration) else (start or 0.0)
        e = stop.seconds if isinstance(stop, Duration) else stop
        return MAudio(self.path, self.start + (s or 0.0), None if e is None else self.start + e)


def _run_ffmpeg(cmd: list):
    try:
        subprocess.run(cmd, check=True, capture_output=True)
    except FileNotFoundError:
        raise MontyError("ffmpeg is not installed", hint="brew install ffmpeg")
    except subprocess.CalledProcessError as e:
        raise MontyError(f"ffmpeg failed: {e.stderr.decode()[:200]}")


class MVideo:
    def __init__(self, path: str, start: float = 0.0, end: float | None = None):
        self.path = _require_file(path, "video")
        self.start = start
        self.end = end

    def monty_repr(self) -> str:
        name = Path(self.path).name
        if self.start or self.end is not None:
            return f"<video {name}[{self.start:g}s:{'' if self.end is None else f'{self.end:g}s'}]>"
        return f"<video {name}>"

    def duration(self) -> float:
        if self.end is not None:
            return self.end - self.start
        out = subprocess.run(
            ["ffprobe", "-v", "error", "-show_entries", "format=duration",
             "-of", "json", self.path],
            capture_output=True,
            check=False,
        )
        if out.returncode != 0:
            raise MontyError("ffprobe failed to read the video", hint="brew install ffmpeg")
        return float(json.loads(out.stdout)["format"]["duration"]) - self.start

    def m_frames(self, every=None) -> list:
        step = every.seconds if isinstance(every, Duration) else (every or 1.0)
        outdir = scratch() / f"frames-{abs(hash((self.path, self.start, self.end, step)))}"
        if not outdir.exists():
            outdir.mkdir()
            cmd = ["ffmpeg", "-y", "-loglevel", "error", "-ss", str(self.start), "-i", self.path]
            if self.end is not None:
                cmd += ["-to", str(self.end - self.start)]
            cmd += ["-vf", f"fps=1/{step}", str(outdir / "f%05d.png")]
            _run_ffmpeg(cmd)
        return [MImage(str(p)) for p in sorted(outdir.glob("f*.png"))]

    def _frame_time(self, i: int, step: float) -> float:
        return self.start + i * step

    def m_find(self, query: str, every=None) -> list:
        step = every.seconds if isinstance(every, Duration) else (every or 1.0)
        frames = self.m_frames(Duration(step))
        hits = [(i, f.m_find(query)) for i, f in enumerate(frames)]
        clips = []
        run_start, best = None, 0.0
        for i, regions in hits:
            if regions:
                if run_start is None:
                    run_start = i
                best = max(best, max(r.conf for r in regions))
            elif run_start is not None:
                clips.append((run_start, i, best))
                run_start, best = None, 0.0
        if run_start is not None:
            clips.append((run_start, len(frames), best))
        return [
            Clip(self, self._frame_time(a, step), self._frame_time(b, step), conf, query)
            for a, b, conf in clips
        ]

    def m_text(self) -> Transcript:
        return MAudio(self.path, self.start, self.end).transcript()

    def m_describe(self) -> str:
        frames = self.m_frames(Duration(max(1.0, self.duration() / 6)))
        return runtime().provider(base.VLM).describe([f.file() for f in frames[:6]])

    def m_ask(self, question: str):
        frames = self.m_frames(Duration(max(1.0, self.duration() / 6)))
        return runtime().provider(base.VLM).ask([f.file() for f in frames[:6]], question)

    def similarity(self, text: str) -> float:
        frames = self.m_frames(Duration(max(1.0, self.duration() / 8)))
        return max((f.similarity(text) for f in frames[:8]), default=0.0)

    def contains(self, query: str) -> "D.Dist":
        clips = self.m_find(query)
        p = 1.0
        for c in clips:
            p *= 1.0 - c.conf
        return D.bernoulli(1.0 - p, via=runtime().provider(base.DETECT).name)

    def slice(self, start, stop) -> "MVideo":
        s = start.seconds if isinstance(start, Duration) else (start or 0.0)
        e = stop.seconds if isinstance(stop, Duration) else stop
        return MVideo(self.path, self.start + (s or 0.0), None if e is None else self.start + e)


class Clip(MVideo):
    """A time range of a video where something was found."""

    def __init__(self, parent: MVideo, start: float, end: float, conf: float, label: str):
        super().__init__(parent.path, start, end)
        self.conf = conf
        self.label = label
        self.evidence = D.bernoulli(conf, via=runtime().provider(base.DETECT).name)

    def monty_repr(self) -> str:
        return (
            f"<clip {self.label} {self.start:g}s to {self.end:g}s>"
            f" ~ {self.evidence.monty_repr()}"
        )
