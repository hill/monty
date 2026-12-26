"""The media worker of monty. It holds the heavy models and answers over JSON
lines on stdin and stdout.

One object per line comes in, {"id", "op", ...arguments}, and one goes out,
{"id", "result"} or {"id", "error"}. `hello` comes first and says which models
there are. Another program that answers the same ops can take this one's place
through MONTY_WORKER.

A path names a PNG or JPEG for the ops on a picture, and a sound file for
`transcribe`. Boxes are in pixels of that picture.
"""

import json
import os
import sys

CLIP = os.environ.get("MONTY_CLIP_MODEL") or "MobileCLIP-S2"
CLIP_WEIGHTS = os.environ.get("MONTY_CLIP_WEIGHTS") or "datacompdr"
YOLO = os.environ.get("MONTY_YOLO_MODEL") or "yolov8s-worldv2.pt"
WHISPER = os.environ.get("MONTY_WHISPER_MODEL") or "mlx-community/whisper-large-v3-turbo"

_loaded = {}


def hello():
    """The id is part of the key an answer is kept under, so it names the
    weights. `calibrated` is a promise that a detector's `conf` is the
    probability it is right, and YOLO makes none."""
    clip = {"name": "mobileclip", "id": f"open_clip/{CLIP}/{CLIP_WEIGHTS}"}
    return {
        "models": {
            "ocr": {"name": "apple-vision", "id": "apple-vision-ocr-1"},
            "embed_text": clip,
            "embed_image": clip,
            "detect": {"name": "yolo-world", "id": f"yolo-world/{YOLO}", "calibrated": False},
            "transcribe": {"name": "whisper", "id": f"mlx-whisper/{WHISPER}"},
        }
    }


def ocr(path):
    from ocrmac import ocrmac

    found = ocrmac.OCR(path, recognition_level="accurate").recognize()
    return {"text": "\n".join(text for text, _, _ in found)}


def _clip():
    if "clip" not in _loaded:
        import open_clip
        import torch

        device = "mps" if torch.backends.mps.is_available() else "cpu"
        model, _, prepare = open_clip.create_model_and_transforms(CLIP, pretrained=CLIP_WEIGHTS)
        _loaded["clip"] = model.to(device).eval(), prepare, open_clip.get_tokenizer(CLIP), device, torch
    return _loaded["clip"]


def embed_text(text):
    model, _, tokens, device, torch = _clip()
    with torch.no_grad():
        return model.encode_text(tokens([text]).to(device))[0].float().cpu().tolist()


def embed_image(path):
    from PIL import Image

    model, prepare, _, device, torch = _clip()
    with Image.open(path) as im:
        tensor = prepare(im.convert("RGB")).unsqueeze(0).to(device)
    with torch.no_grad():
        return model.encode_image(tensor)[0].float().cpu().tolist()


def detect(path, query):
    if "yolo" not in _loaded:
        from ultralytics import YOLOWorld

        _loaded["yolo"] = YOLOWorld(YOLO)
    model = _loaded["yolo"]
    model.set_classes([query])
    found = [
        {"box": [float(v) for v in box.xyxy[0]], "conf": float(box.conf[0])}
        for result in model.predict(path, verbose=False)
        for box in result.boxes
    ]
    return sorted(found, key=lambda d: -d["conf"])


def transcribe(path):
    import mlx_whisper

    heard = mlx_whisper.transcribe(path, path_or_hf_repo=WHISPER, word_timestamps=True)
    words = [
        {"word": w["word"].strip(), "start": float(w["start"]), "end": float(w["end"])}
        for segment in heard.get("segments", [])
        for w in segment.get("words", [])
    ]
    return {"text": heard.get("text", ""), "words": words}


OPS = {f.__name__: f for f in (hello, ocr, embed_text, embed_image, detect, transcribe)}


def main():
    # A library that prints would break a line of JSON in two, so whatever
    # they write to stdout goes to stderr.
    replies = os.fdopen(os.dup(1), "w", encoding="utf-8")
    os.dup2(2, 1)
    for line in sys.stdin:
        if not line.strip():
            continue
        request = json.loads(line)
        reply = {"id": request.pop("id", None)}
        op = request.pop("op", None)
        try:
            if op not in OPS:
                raise ValueError(f"this worker has no {op}")
            reply["result"] = OPS[op](**request)
        except Exception as e:
            reply["error"] = f"{type(e).__name__}: {e}"
        replies.write(json.dumps(reply) + "\n")
        replies.flush()


if __name__ == "__main__":
    main()
