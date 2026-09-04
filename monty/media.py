import hashlib
import json
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path

from . import dist as D
from . import types as T
from . import validate as V
from .cache import content_hash
from .errors import MontyError
from .providers import base
from .runtime import runtime
from .values import MISSING, Duration, is_number, seconds

_scratch: Path | None = None


def _scratch_name(prefix: str, *parts) -> str:
    payload = json.dumps(parts, sort_keys=True, separators=(",", ":"), default=str)
    digest = hashlib.sha256(payload.encode()).hexdigest()[:20]
    return f"{prefix}-{digest}"


def scratch() -> Path:
    global _scratch
    if _scratch is None:
        _scratch = Path(tempfile.mkdtemp(prefix="monty-"))
    return _scratch


def write_png(width: int, height: int, rgba: bytes) -> str:
    """An RGBA buffer as a PNG in the scratch directory, named by its
    content so the same picture is the same file. Written by hand rather
    than through Pillow so that painting an image needs nothing installed."""
    import struct
    import zlib

    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    stride = width * 4
    rows = b"".join(b"\x00" + rgba[y * stride : (y + 1) * stride] for y in range(height))
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    # Named by the pixels rather than the file, since zlib's output is not
    # the same on every machine and a name that changed with it would make
    # a transcript differ between two computers.
    digest = hashlib.sha256(struct.pack(">II", width, height) + rgba).hexdigest()
    out = scratch() / (_scratch_name("paint", digest) + ".png")
    if not out.exists():
        out.write_bytes(png)
    return str(out)


def _require_file(path: str, kind: str) -> str:
    p = Path(path).expanduser()
    if not p.exists():
        raise MontyError(f"no such {kind} file: {path}")
    return str(p)


def cosine(a: list, b: list) -> float:
    if len(a) != len(b):
        raise MontyError("embeddings must have the same dimension")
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
            out[field] = float(v) if is_number(v) else MISSING
        elif spec == "bool":
            out[field] = v if isinstance(v, bool) else MISSING
        else:
            out[field] = v if isinstance(v, str) else MISSING
    return out


# Rec. 709 luma coefficients, ITU-R BT.709. These weight the encoded
# channels, which is what a program comparing rendered output means by how
# light a pixel is. Relative luminance would need the sRGB transfer function
# undone first, so this member is called luma and not luminance.
LUMA = (0.2126, 0.7152, 0.0722)


@dataclass(frozen=True)
class Colour:
    """One pixel. Four channels, 0 to 255, alpha kept because an image that
    arrived transparent has not become opaque."""

    r: int
    g: int
    b: int
    a: int = 255

    def monty_repr(self) -> str:
        hexes = f"#{self.r:02x}{self.g:02x}{self.b:02x}"
        return hexes if self.a == 255 else hexes + f"{self.a:02x}"

    @property
    def luma(self) -> float:
        return sum(w * c for w, c in zip(LUMA, (self.r, self.g, self.b)))

    def attr(self, name: str):
        """A member, as a monty value. The channels are whole numbers here
        and nums there, because monty has one numeric type."""
        if name in ("r", "g", "b", "a"):
            return float(getattr(self, name))
        if name == "luma":
            return self.luma
        if name == "hex":
            return self.monty_repr()
        raise MontyError(f"Colour has no field {name!r}")

    def distance(self, other: "Colour") -> int:
        """The largest difference across the four channels. Chebyshev, not
        a perceptual metric: the question this layer asks is whether the
        encoder wrote what the renderer meant."""
        return max(
            abs(self.r - other.r),
            abs(self.g - other.g),
            abs(self.b - other.b),
            abs(self.a - other.a),
        )


def channel(value, what: str) -> int:
    """A channel is a whole number from 0 to 255. Out of range fails rather
    than clamping, because clamping is information thrown away in silence."""
    if not isinstance(value, (int, float)) or float(value) != int(value):
        raise MontyError(f"{what} wants a whole number, got {value}")
    n = int(value)
    if not 0 <= n <= 255:
        raise MontyError(f"{what} is {n}, outside 0 to 255")
    return n


def colour_of_hex(text: str) -> Colour:
    """CSS Color 4 hex notation: #rgb, #rgba, #rrggbb or #rrggbbaa."""
    if not isinstance(text, str):
        raise MontyError(f"colour wants a hex string, got {text}")
    digits = text.removeprefix("#")
    if len(digits) not in (3, 4, 6, 8) or any(d not in "0123456789abcdefABCDEF" for d in digits):
        raise MontyError(
            f"colour wants hex like \"#1e1e2e\", got {text!r}",
        )
    if len(digits) in (3, 4):
        digits = "".join(d + d for d in digits)
    parts = [int(digits[i : i + 2], 16) for i in range(0, len(digits), 2)]
    return Colour(*parts) if len(parts) == 4 else Colour(*parts, 255)


def _coord(value, axis: str, extent: int, line: int) -> int:
    """A coordinate is a whole number inside the view. Fractions fail rather
    than flooring: a pixel at 1.5 is a question about resampling, and the
    program should ask it out loud."""
    if not isinstance(value, (int, float)) or float(value) != int(value):
        raise MontyError(
            f"{axis} must be a whole number, got {value}",
            line,
            hint=f"floor({axis})",
        )
    i = int(value)
    if not -extent <= i < extent:
        raise MontyError(f"{axis} {i} out of range for extent {extent}", line)
    return i % extent if extent else 0


def _span(span, extent: int, line: int) -> range:
    """A slice bound clamps, exactly as a list slice does."""
    start, stop = span.start, span.stop
    for bound in (start, stop):
        if bound is not None and (
            not isinstance(bound, (int, float)) or float(bound) != int(bound)
        ):
            raise MontyError(f"a slice bound must be a whole number, got {bound}", line)
    lo = 0 if start is None else int(start)
    hi = extent if stop is None else int(stop)
    lo = lo + extent if lo < 0 else lo
    hi = hi + extent if hi < 0 else hi
    lo = max(0, min(lo, extent))
    hi = max(lo, min(hi, extent))
    return range(lo, hi)


@dataclass(frozen=True)
class Span:
    """The evaluated bounds of one axis of a two-key subscript. The parser
    builds ast.Span from source; this is what it becomes at run time."""

    start: float | None
    stop: float | None


class DetectionScore:
    """A detector ranking score without a probability calibration claim."""

    def __init__(self, value: float, via: str):
        self.value = value
        self.via = via

    def monty_repr(self) -> str:
        return f"score({self.value:.2f}) via {self.via}"


def _detection_evidence(conf: float, via: str, calibrated: bool):
    if calibrated:
        return D.bernoulli(conf, via=via)
    return DetectionScore(conf, via)


def _calibrated_detector(operation: str):
    provider = runtime().provider(base.DETECT)
    if not provider.calibrated_confidence:
        raise MontyError(
            f"{operation} needs a calibrated detector before scores can become probabilities"
        )
    return provider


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
        provider = runtime().provider(base.DETECT)
        return [
            Region(
                self,
                d["box"],
                d["conf"],
                d.get("label", query),
                via=provider.name,
                calibrated=provider.calibrated_confidence,
            )
            for d in self._detections(query)
        ]

    def m_count(self, query: str) -> D.Dist:
        provider = _calibrated_detector("count")
        confs = [d["conf"] for d in self._detections(query)]
        d = D.Dist(
            lambda r: float(sum(r.random() < c for c in confs)),
            label=f'count("{query}")',
            via=provider.name,
        )
        return d

    def contains(self, query: str) -> D.Dist:
        provider = _calibrated_detector("image containment")
        confs = [d["conf"] for d in self._detections(query)]
        p = 1.0
        for c in confs:
            p *= 1.0 - c
        return D.bernoulli(1.0 - p, via=provider.name)

    def m_describe(self) -> str:
        return runtime().cached(
            base.VLM, "describe", self.path, self._request(),
            lambda p: p.describe([self.file()]),
        )

    def m_ask(self, question):
        if isinstance(question, T.RecordT):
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
        return cosine(self.embedding(), text_vec)

    def index(self, key):
        if isinstance(key, Region):
            if key.path != self.path:
                raise MontyError("an image and its region must have the same source image")
            return MImage(self.path, key.box)
        raise MontyError(
            "one image index is a region, like img[hits[0]]; two are pixels,"
            " like img[x, y]"
        )

    # ---- the exact layer -------------------------------------------------
    #
    # Nothing below calls a model, and nothing below returns evidence. A
    # pixel is a fact, and so is an extent.

    def bounds(self) -> tuple:
        """The view's box in source coordinates, whole and clamped to the
        source. A detector's box may hang off an edge; a decoded buffer
        cannot."""
        w, h = runtime().size(self.path)
        if self.box is None:
            return (0, 0, w, h)
        x1, y1, x2, y2 = (round(v) for v in self.box)
        x1 = max(0, min(x1, w))
        y1 = max(0, min(y1, h))
        return (x1, y1, max(x1, min(x2, w)), max(y1, min(y2, h)))

    def extent(self) -> tuple:
        x1, y1, x2, y2 = self.bounds()
        return (x2 - x1, y2 - y1)

    def attr(self, name: str):
        """width and height read the header, x and y come from the box. All
        four are cheap, which is why they are attributes and pixels() is a
        method."""
        x1, y1, x2, y2 = self.bounds()
        values = {"width": x2 - x1, "height": y2 - y1, "x": x1, "y": y1}
        if name not in values:
            raise MontyError(f"{self.type_name()} has no field {name!r}")
        return float(values[name])

    def type_name(self) -> str:
        return "Region" if isinstance(self, Region) else "Image"

    def buffer(self) -> tuple:
        box = None if self.box is None else self.bounds()
        return runtime().pixels(self.path, box)

    def at(self, x, y, line: int = 0) -> Colour:
        w, h = self.extent()
        cx = _coord(x, "x", w, line)
        cy = _coord(y, "y", h, line)
        bw, _, data = self.buffer()
        i = (cy * bw + cx) * 4
        return Colour(data[i], data[i + 1], data[i + 2], data[i + 3])

    def row(self, span, y, line: int = 0) -> list:
        w, h = self.extent()
        cy = _coord(y, "y", h, line)
        bw, _, data = self.buffer()
        out = []
        for cx in _span(span, w, line):
            i = (cy * bw + cx) * 4
            out.append(Colour(data[i], data[i + 1], data[i + 2], data[i + 3]))
        return out

    def column(self, x, span, line: int = 0) -> list:
        w, h = self.extent()
        cx = _coord(x, "x", w, line)
        bw, _, data = self.buffer()
        out = []
        for cy in _span(span, h, line):
            i = (cy * bw + cx) * 4
            out.append(Colour(data[i], data[i + 1], data[i + 2], data[i + 3]))
        return out

    def view(self, xs, ys, line: int = 0) -> "MImage":
        """A rectangular view. Bounds are relative to this view, as a slice
        of a slice is for a string, and nothing decodes here."""
        w, h = self.extent()
        x1, y1, _, _ = self.bounds()
        xr = _span(xs, w, line)
        yr = _span(ys, h, line)
        return MImage(
            self.path,
            (x1 + xr.start, y1 + yr.start, x1 + xr.stop, y1 + yr.stop),
        )

    def m_pixels(self) -> list:
        """Every pixel of this view, row major. This materialises, which is
        why it is spelled as work."""
        w, h, data = self.buffer()
        return [
            Colour(data[i], data[i + 1], data[i + 2], data[i + 3])
            for i in range(0, w * h * 4, 4)
        ]

    def compare(self, other: "MImage", tolerance: float) -> dict:
        """Every pixel within a tolerance, and where the worst one is. The
        report is what a failed assertion prints, because two images print
        their filenames and a reader learns nothing from that."""
        mine = self.extent()
        theirs = other.extent()
        if mine != theirs:
            raise MontyError(
                f"near wants images of one size, got {mine[0]}x{mine[1]}"
                f" and {theirs[0]}x{theirs[1]}"
            )
        w, h, a = self.buffer()
        _, _, b = other.buffer()
        differ, worst, where = 0, -1, (0, 0)
        # Identical rows are the common case in a golden test, and comparing
        # their bytes skips four subtractions per pixel.
        for y in range(h):
            row = slice(y * w * 4, (y + 1) * w * 4)
            if a[row] == b[row]:
                continue
            for x in range(w):
                i = (y * w + x) * 4
                gap = max(abs(a[i + c] - b[i + c]) for c in range(4))
                if gap > tolerance:
                    differ += 1
                    if gap > worst:
                        worst, where = gap, (x, y)
        return {
            "same": differ == 0,
            "differ": differ,
            "total": w * h,
            "worst": worst,
            "at": where,
            "left": self.at(*where) if differ else None,
            "right": other.at(*where) if differ else None,
        }


class Region(MImage):
    """A detected area of an image. Usable anywhere an image is."""

    def __init__(
        self,
        parent: MImage,
        box,
        conf: float,
        label: str,
        via: str,
        calibrated: bool = False,
    ):
        root_box = tuple(box)
        if parent.box is not None:
            offset_x, offset_y = parent.box[:2]
            x1, y1, x2, y2 = root_box
            root_box = (
                x1 + offset_x,
                y1 + offset_y,
                x2 + offset_x,
                y2 + offset_y,
            )
        super().__init__(parent.path, root_box)
        self.conf = conf
        self.label = label
        self.evidence = _detection_evidence(conf, via, calibrated)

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
        return cosine(p.embed_text(self.text), p.embed_text(text))


class TimedMedia:
    """A file and a time range within it. Subclasses name the kind, which
    is what the reader sees and what a missing file is reported as."""

    kind = "media"

    def __init__(self, path: str, start: float = 0.0, end: float | None = None):
        self.path = _require_file(path, self.kind)
        _check_media_range(start, end)
        self.start = start
        self.end = end

    def monty_repr(self) -> str:
        name = Path(self.path).name
        if self.start or self.end is not None:
            stop = "" if self.end is None else f"{self.end:g}s"
            return f"<{self.kind} {name}[{self.start:g}s:{stop}]>"
        return f"<{self.kind} {name}>"

    def slice(self, start, stop) -> "TimedMedia":
        span = _nested_range(self.start, self.end, seconds(start, 0.0), seconds(stop))
        return type(self)(self.path, *span)


class MAudio(TimedMedia):
    kind = "audio"

    def file(self) -> str:
        if not self.start and self.end is None:
            return self.path
        out = scratch() / (
            _scratch_name("cut", content_hash(self.path), self.start, self.end) + ".wav"
        )
        if not out.exists():
            cmd = ["ffmpeg", "-y", "-loglevel", "error", "-i", self.path, "-ss", str(self.start)]
            if self.end is not None:
                cmd += ["-t", f"{self.end - self.start:g}"]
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


def _check_media_range(start: float, end: float | None):
    if start < 0 or (end is not None and end <= start):
        raise MontyError("media slices need a valid time range")


def _nested_range(parent_start, parent_end, start, end) -> tuple:
    if start < 0 or (end is not None and end <= start):
        raise MontyError("a media slice needs a valid time range")
    absolute_start = parent_start + start
    absolute_end = parent_end if end is None else parent_start + end
    if parent_end is not None and (
        absolute_start >= parent_end or absolute_end is None or absolute_end > parent_end
    ):
        raise MontyError("a media slice must stay inside its parent")
    return absolute_start, absolute_end


def _run_ffmpeg(cmd: list):
    try:
        subprocess.run(cmd, check=True, capture_output=True)
    except FileNotFoundError:
        raise MontyError("ffmpeg is not installed", hint="brew install ffmpeg")
    except subprocess.CalledProcessError as e:
        raise MontyError(f"ffmpeg failed: {e.stderr.decode()[:200]}")


class MVideo(TimedMedia):
    kind = "video"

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
        step = seconds(every, 1.0)
        if step <= 0:
            raise MontyError("frames wants a positive frame interval")
        outdir = scratch() / _scratch_name(
            "frames", content_hash(self.path), self.start, self.end, step
        )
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
        step = seconds(every, 1.0)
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
        provider = _calibrated_detector("video containment")
        clips = self.m_find(query)
        p = 1.0
        for c in clips:
            p *= 1.0 - c.conf
        return D.bernoulli(1.0 - p, via=provider.name)


class Clip(MVideo):
    """A time range of a video where something was found."""

    def __init__(self, parent: MVideo, start: float, end: float, conf: float, label: str):
        super().__init__(parent.path, start, end)
        self.conf = conf
        self.label = label
        provider = runtime().provider(base.DETECT)
        self.evidence = _detection_evidence(
            conf, provider.name, provider.calibrated_confidence
        )

    def monty_repr(self) -> str:
        return (
            f"<clip {self.label} {self.start:g}s to {self.end:g}s>"
            f" ~ {self.evidence.monty_repr()}"
        )

    def slice(self, start, stop) -> MVideo:
        # A range of a clip is a range of video. It drops the label and the
        # confidence, because neither was claimed about the smaller range.
        return MVideo(self.path, self.start, self.end).slice(start, stop)
