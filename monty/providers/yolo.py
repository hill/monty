import os

from .base import DETECT, Provider, missing_dep, model_ids


class YoloWorldDetector(Provider):
    """Open-vocabulary detection with YOLO-World via ultralytics."""

    name = "yolo-world"

    def __init__(self):
        self._weights = os.environ.get("MONTY_YOLO_MODEL", "yolov8s-worldv2.pt")
        self.model_id = model_ids()[DETECT]
        self._model = None

    def _load(self):
        if self._model is None:
            try:
                from ultralytics import YOLOWorld
            except ImportError:
                raise missing_dep("ultralytics")
            self._model = YOLOWorld(self._weights)
        return self._model

    def detect(self, path, query):
        model = self._load()
        model.set_classes([query])
        results = model.predict(path, verbose=False)
        out = []
        for r in results:
            for box in r.boxes:
                x1, y1, x2, y2 = (float(v) for v in box.xyxy[0])
                out.append({
                    "box": [x1, y1, x2, y2],
                    "conf": float(box.conf[0]),
                    "label": query,
                })
        return sorted(out, key=lambda d: -d["conf"])
