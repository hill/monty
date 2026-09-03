import os

from .base import TRANSCRIBE, Provider, missing_dep, model_ids


class WhisperTranscriber(Provider):
    """Local speech-to-text with word timestamps via mlx-whisper."""

    name = "whisper"

    def __init__(self):
        self.repo = os.environ.get(
            "MONTY_WHISPER_MODEL", "mlx-community/whisper-large-v3-turbo"
        )
        self.model_id = model_ids()[TRANSCRIBE]

    def transcribe(self, path):
        try:
            import mlx_whisper
        except ImportError:
            raise missing_dep("mlx-whisper")
        result = mlx_whisper.transcribe(
            path, path_or_hf_repo=self.repo, word_timestamps=True
        )
        words = []
        for seg in result.get("segments", []):
            for w in seg.get("words", []):
                words.append({
                    "word": w["word"].strip(),
                    "start": float(w["start"]),
                    "end": float(w["end"]),
                })
        return {"text": result.get("text", ""), "words": words}
