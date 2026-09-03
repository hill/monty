from .base import OCR, Provider, missing_dep, model_ids


class VisionOCR(Provider):
    """Apple's Vision framework via ocrmac. No model download, ~100-300ms."""

    name = "apple-vision"
    model_id = model_ids()[OCR]

    def ocr(self, path):
        try:
            from ocrmac import ocrmac
        except ImportError:
            raise missing_dep("ocrmac")
        try:
            from PIL import Image as PILImage
        except ImportError:
            raise missing_dep("pillow")
        results = ocrmac.OCR(path, recognition_level="accurate").recognize()
        with PILImage.open(path) as im:
            width, height = im.size
        words = []
        for text, conf, box in results:
            # ocrmac boxes are normalised [x, y, w, h] with a bottom-left origin.
            x, y, w, h = box
            words.append({
                "text": text,
                "conf": conf,
                "box": [x * width, (1 - y - h) * height, (x + w) * width, (1 - y) * height],
            })
        return {"text": "\n".join(w["text"] for w in words), "words": words}
