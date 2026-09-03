"""VLM operations over the OpenAI-compatible /v1 API that llama.cpp,
LM Studio, vLLM and Ollama all expose."""

import base64
import json
import os
import urllib.error
import urllib.request

from ..errors import MontyError
from .base import Provider


def _get(url: str, timeout: float = 3.0):
    with urllib.request.urlopen(url, timeout=timeout) as resp:
        return json.loads(resp.read())


def reachable(url: str) -> bool:
    try:
        _get(url)
        return True
    except (urllib.error.URLError, OSError, ValueError):
        return False


class OpenAICompatVLM(Provider):
    name = "openai-compat"

    def __init__(self, base_url: str):
        self.base = base_url.rstrip("/")
        self.model = os.environ.get("MONTY_VLM") or self._first_model()
        self.model_id = f"openai/{self.base}/{self.model}"

    def _first_model(self) -> str:
        try:
            data = _get(f"{self.base}/models")
            return data["data"][0]["id"]
        except (urllib.error.URLError, OSError, ValueError, LookupError):
            raise MontyError(
                f"cannot list models at {self.base}",
                hint="set MONTY_VLM to the model name, or start the server",
            )

    def _chat(self, prompt: str, paths: list, schema=None) -> str:
        content = [{"type": "text", "text": prompt}]
        for p in paths:
            mime = "image/png" if p.lower().endswith(".png") else "image/jpeg"
            with open(p, "rb") as f:
                b64 = base64.b64encode(f.read()).decode()
            content.append(
                {"type": "image_url", "image_url": {"url": f"data:{mime};base64,{b64}"}}
            )
        body = {
            "model": self.model,
            "messages": [{"role": "user", "content": content}],
        }
        if schema is not None:
            body["response_format"] = {
                "type": "json_schema",
                "json_schema": {"name": "extract", "schema": schema, "strict": True},
            }
        req = urllib.request.Request(
            f"{self.base}/chat/completions",
            data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(req, timeout=600) as resp:
                data = json.loads(resp.read())
        except urllib.error.HTTPError as e:
            detail = e.read().decode()[:200]
            raise MontyError(f"the model server rejected the request: {detail}")
        except urllib.error.URLError as e:
            raise MontyError(
                f"cannot reach the model server at {self.base} ({e.reason})",
                hint="start llama-server or ollama, or set MONTY_VLM_URL",
            )
        return data["choices"][0]["message"]["content"]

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


def default_vlm() -> Provider:
    """Pick a VLM server. Explicit URL wins, then Ollama, then llama.cpp."""
    url = os.environ.get("MONTY_VLM_URL")
    if url:
        return OpenAICompatVLM(url)
    if reachable("http://localhost:11434/api/version"):
        from .ollama import OllamaVLM

        return OllamaVLM()
    if reachable("http://localhost:8080/v1/models"):
        return OpenAICompatVLM("http://localhost:8080/v1")
    from .ollama import OllamaVLM

    return OllamaVLM()
