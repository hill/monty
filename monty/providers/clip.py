import os

from .base import Provider, missing_dep


class ClipEmbedder(Provider):
    """Joint image and text embeddings via open_clip, on MPS where available."""

    name = "mobileclip"

    def __init__(self):
        arch = os.environ.get("MONTY_CLIP_MODEL", "MobileCLIP-S2")
        pretrained = os.environ.get("MONTY_CLIP_WEIGHTS", "datacompdr")
        self.model_id = f"open_clip/{arch}/{pretrained}"
        self._arch, self._pretrained = arch, pretrained
        self._model = None

    def _load(self):
        if self._model is None:
            try:
                import open_clip
                import torch
            except ImportError:
                raise missing_dep("open_clip_torch")
            self._torch = torch
            self._device = "mps" if torch.backends.mps.is_available() else "cpu"
            model, _, preprocess = open_clip.create_model_and_transforms(
                self._arch, pretrained=self._pretrained
            )
            self._model = model.to(self._device).eval()
            self._preprocess = preprocess
            self._tokenizer = open_clip.get_tokenizer(self._arch)
        return self._model

    def embed_text(self, text):
        model = self._load()
        with self._torch.no_grad():
            toks = self._tokenizer([text]).to(self._device)
            vec = model.encode_text(toks)[0]
        return vec.float().cpu().tolist()

    def embed_image(self, path):
        try:
            from PIL import Image as PILImage
        except ImportError:
            raise missing_dep("pillow")
        model = self._load()
        with PILImage.open(path) as im:
            tensor = self._preprocess(im.convert("RGB")).unsqueeze(0).to(self._device)
        with self._torch.no_grad():
            vec = model.encode_image(tensor)[0]
        return vec.float().cpu().tolist()
