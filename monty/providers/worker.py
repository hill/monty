"""Media worker. Runs inside the venv that `monty setup` provisions and
serves the heavy models to the monty binary over JSON-lines on stdio.

Self-contained on purpose, stdlib plus the model libraries, no monty
imports, so `monty setup` can copy this one file next to its venv.

Protocol: one JSON object per line in, {"id", "op", ...params} -> one
JSON object per line out, {"id", "result"} or {"id", "error"}.
"""

import hashlib
import json
import os
import sys
import tempfile

_models = {}

MODEL_IDS = {
    "ocr": "apple-vision-ocr-1",
    "embed": "open_clip/{arch}/{weights}".format(
        arch=os.environ.get("MONTY_CLIP_MODEL", "MobileCLIP-S2"),
        weights=os.environ.get("MONTY_CLIP_WEIGHTS", "datacompdr"),
    ),
    "detect": "yolo-world/{w}".format(w=os.environ.get("MONTY_YOLO_MODEL", "yolov8s-worldv2.pt")),
    "transcribe": "mlx-whisper/{m}".format(
        m=os.environ.get("MONTY_WHISPER_MODEL", "mlx-community/whisper-large-v3-turbo")
    ),
}


def op_hello():
    return {"model_ids": MODEL_IDS}


def op_ocr(path):
    from ocrmac import ocrmac
    from PIL import Image

    results = ocrmac.OCR(path, recognition_level="accurate").recognize()
    with Image.open(path) as im:
        width, height = im.size
    words = []
    for text, conf, box in results:
        x, y, w, h = box
        words.append({
            "text": text,
            "conf": conf,
            "box": [x * width, (1 - y - h) * height, (x + w) * width, (1 - y) * height],
        })
    return {"text": "\n".join(w["text"] for w in words), "words": words}


def _clip():
    if "clip" not in _models:
        import open_clip
        import torch

        arch = os.environ.get("MONTY_CLIP_MODEL", "MobileCLIP-S2")
        weights = os.environ.get("MONTY_CLIP_WEIGHTS", "datacompdr")
        device = "mps" if torch.backends.mps.is_available() else "cpu"
        model, _, preprocess = open_clip.create_model_and_transforms(arch, pretrained=weights)
        _models["clip"] = (
            model.to(device).eval(), preprocess, open_clip.get_tokenizer(arch), device, torch,
        )
    return _models["clip"]


def op_embed_text(text):
    model, _, tokenizer, device, torch = _clip()
    with torch.no_grad():
        vec = model.encode_text(tokenizer([text]).to(device))[0]
    return vec.float().cpu().tolist()


def op_embed_image(path):
    from PIL import Image

    model, preprocess, _, device, torch = _clip()
    with Image.open(path) as im:
        tensor = preprocess(im.convert("RGB")).unsqueeze(0).to(device)
    with torch.no_grad():
        vec = model.encode_image(tensor)[0]
    return vec.float().cpu().tolist()


def op_detect(path, query):
    if "yolo" not in _models:
        from ultralytics import YOLOWorld

        _models["yolo"] = YOLOWorld(os.environ.get("MONTY_YOLO_MODEL", "yolov8s-worldv2.pt"))
    model = _models["yolo"]
    model.set_classes([query])
    out = []
    for r in model.predict(path, verbose=False):
        for box in r.boxes:
            x1, y1, x2, y2 = (float(v) for v in box.xyxy[0])
            out.append({"box": [x1, y1, x2, y2], "conf": float(box.conf[0]), "label": query})
    return sorted(out, key=lambda d: -d["conf"])


def op_transcribe(path):
    import mlx_whisper

    repo = os.environ.get("MONTY_WHISPER_MODEL", "mlx-community/whisper-large-v3-turbo")
    result = mlx_whisper.transcribe(path, path_or_hf_repo=repo, word_timestamps=True)
    words = []
    for seg in result.get("segments", []):
        for w in seg.get("words", []):
            words.append({
                "word": w["word"].strip(),
                "start": float(w["start"]),
                "end": float(w["end"]),
            })
    return {"text": result.get("text", ""), "words": words}


def op_crop(path, box):
    from PIL import Image

    key = hashlib.sha256(f"{path}{box}".encode()).hexdigest()[:16]
    out = os.path.join(tempfile.gettempdir(), f"monty-crop-{key}.png")
    if not os.path.exists(out):
        with Image.open(path) as im:
            im.crop(tuple(int(v) for v in box)).save(out)
    return {"path": out}


def op_size(path):
    from PIL import Image

    with Image.open(path) as im:
        return {"width": int(im.width), "height": int(im.height)}


def op_pixels(path, box=None):
    """Raw RGBA for a view, written to a file rather than sent inline.

    The caller reads bytes it does not have to parse, and cropping here
    means only the requested view crosses the pipe.
    """
    from PIL import Image

    key = hashlib.sha256(f"{path}{box}".encode()).hexdigest()[:16]
    out = os.path.join(tempfile.gettempdir(), f"monty-pixels-{key}.rgba")
    with Image.open(path) as im:
        view = im.convert("RGBA")
        if box:
            view = view.crop(tuple(int(v) for v in box))
        if not os.path.exists(out):
            with open(out, "wb") as f:
                f.write(view.tobytes())
        return {"path": out, "width": int(view.width), "height": int(view.height)}


OPS = {
    "hello": op_hello,
    "ocr": op_ocr,
    "embed_text": op_embed_text,
    "embed_image": op_embed_image,
    "detect": op_detect,
    "transcribe": op_transcribe,
    "crop": op_crop,
    "size": op_size,
    "pixels": op_pixels,
}


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        req = json.loads(line)
        rid = req.pop("id", None)
        op = req.pop("op", None)
        try:
            result = OPS[op](**req)
            reply = {"id": rid, "result": result}
        except Exception as e:  # noqa: BLE001, errors must reach the caller
            reply = {"id": rid, "error": f"{type(e).__name__}: {e}"}
        sys.stdout.write(json.dumps(reply) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
