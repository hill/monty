import base64
import json
import os
import urllib.error
import urllib.request

from ..errors import MontyError
from .base import Provider


class OllamaVLM(Provider):
    """Vision-language operations over Ollama's chat API."""

    name = "ollama"

    def __init__(self):
        self.model = os.environ.get("MONTY_VLM", "qwen3-vl:4b")
        self.host = os.environ.get("OLLAMA_HOST", "http://localhost:11434")
        self.model_id = f"ollama/{self.model}"

    def _chat(self, prompt: str, paths: list, schema=None) -> str:
        images = []
        for p in paths:
            with open(p, "rb") as f:
                images.append(base64.b64encode(f.read()).decode())
        message = {"role": "user", "content": prompt}
        if images:
            message["images"] = images
        body = {"model": self.model, "messages": [message], "stream": False}
        if schema is not None:
            body["format"] = schema
        req = urllib.request.Request(
            f"{self.host}/api/chat",
            data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(req, timeout=300) as resp:
                data = json.loads(resp.read())
        except urllib.error.URLError as e:
            raise MontyError(
                f"cannot reach ollama at {self.host} ({e.reason})",
                hint=f"ollama serve, then ollama pull {self.model}",
            )
        return data["message"]["content"]

    def describe(self, paths):
        prompt = "Describe this image in two sentences." if len(paths) == 1 else (
            "These are frames sampled from one video, in order. "
            "Describe what happens in two sentences."
        )
        return self._chat(prompt, paths).strip()

    def ask(self, paths, question, schema=None):
        if schema is not None:
            prompt = question or (
                "Extract the requested fields from the image. "
                "Answer with JSON matching the schema."
            )
            raw = self._chat(prompt, paths, schema=schema)
            try:
                return json.loads(raw)
            except json.JSONDecodeError:
                raise MontyError(f"the model returned invalid JSON: {raw[:120]}")
        return self._chat(question, paths).strip()
