"""VLM operations over the OpenAI-compatible /v1 API that llama.cpp,
LM Studio, vLLM and Ollama all expose."""

import base64
import json
import os
import urllib.error
import urllib.request

from ..errors import MontyError
from .base import Provider, VLMProvider

# Where a local VLM server listens if nobody said otherwise: ollama, then
# llama.cpp. `monty setup` reports on the same two.
VLM_PROBES = (
    "http://localhost:11434/api/version",
    "http://localhost:8080/v1/models",
)


def _get(url: str, timeout: float = 3.0):
    with urllib.request.urlopen(url, timeout=timeout) as resp:
        return json.loads(resp.read())


def reachable(url: str) -> bool:
    try:
        _get(url)
        return True
    except (urllib.error.URLError, OSError, ValueError):
        return False


class OpenAICompatVLM(VLMProvider):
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


def default_vlm() -> Provider:
    """Pick a VLM server. Explicit URL wins, then Ollama, then llama.cpp."""
    url = os.environ.get("MONTY_VLM_URL")
    if url:
        return OpenAICompatVLM(url)
    ollama_probe, llama_probe = VLM_PROBES
    if not reachable(ollama_probe) and reachable(llama_probe):
        return OpenAICompatVLM("http://localhost:8080/v1")
    # Ollama is both the first choice and what a machine with no server at
    # all gets, so its error message is the one that says what to install.
    from .ollama import OllamaVLM

    return OllamaVLM()
