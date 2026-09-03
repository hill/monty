"""Each media backend without its heavy library, and the model ids they
all key the cache with."""

import sys

import pytest

from monty.errors import MontyError
from monty.providers import base, remote
from monty.providers.clip import ClipEmbedder
from monty.providers.ocr import VisionOCR
from monty.providers.ollama import OllamaVLM
from monty.providers.openai_compat import OpenAICompatVLM
from monty.providers.whisper import WhisperTranscriber
from monty.providers.yolo import YoloWorldDetector


def hide(monkeypatch, *modules):
    """A module set to None in sys.modules raises ImportError on import,
    which is what a machine without the media extra looks like."""
    for name in modules:
        monkeypatch.setitem(sys.modules, name, None)


@pytest.mark.parametrize(
    ("build", "call", "hidden", "package"),
    [
        (VisionOCR, lambda p: p.ocr("x.png"), ("ocrmac",), "ocrmac"),
        (ClipEmbedder, lambda p: p.embed_text("x"), ("open_clip", "torch"), "open_clip_torch"),
        (ClipEmbedder, lambda p: p.embed_image("x.png"), ("PIL",), "pillow"),
        (YoloWorldDetector, lambda p: p.detect("x.png", "cat"), ("ultralytics",), "ultralytics"),
        (WhisperTranscriber, lambda p: p.transcribe("x.wav"), ("mlx_whisper",), "mlx-whisper"),
    ],
)
def test_a_backend_without_its_library_says_which_package(
    monkeypatch, build, call, hidden, package
):
    hide(monkeypatch, *hidden)
    with pytest.raises(MontyError, match=package):
        call(build())


def test_the_missing_package_error_names_the_way_to_install_it():
    error = base.missing_dep("pillow")
    assert "pillow" in error.message
    assert "uv sync --extra media" in error.hint


class Recorder(base.VLMProvider):
    """A VLM whose only model is the last prompt it was handed."""

    def __init__(self):
        self.seen = None

    def _chat(self, prompt, paths, schema=None):
        self.seen = (prompt, tuple(paths), schema)
        return '  {"total": 3}  '


def test_describe_asks_about_one_image_or_a_run_of_frames():
    provider = Recorder()
    provider.describe(["a.png"])
    assert provider.seen[0].startswith("Describe this image")
    provider.describe(["a.png", "b.png"])
    assert "frames sampled from one video" in provider.seen[0]


def test_ask_returns_text_without_a_schema_and_json_with_one():
    provider = Recorder()
    assert provider.ask(["a.png"], "how many?") == '{"total": 3}'
    assert provider.seen[2] is None
    assert provider.ask(["a.png"], None, {"type": "object"}) == {"total": 3}
    assert provider.seen[0].startswith("Extract the requested fields")


def test_a_model_that_answers_with_something_other_than_json_is_refused():
    provider = Recorder()
    provider._chat = lambda *a, **k: "sorry, I cannot"
    with pytest.raises(MontyError, match="invalid JSON"):
        provider.ask(["a.png"], None, {"type": "object"})


def test_both_vlm_backends_share_the_one_pair_of_operations():
    assert OllamaVLM.describe is base.VLMProvider.describe
    assert OpenAICompatVLM.describe is base.VLMProvider.describe
    assert OllamaVLM.ask is base.VLMProvider.ask
    assert OpenAICompatVLM.ask is base.VLMProvider.ask


def test_ollama_says_where_it_looked_when_the_server_is_not_there(monkeypatch):
    monkeypatch.setenv("OLLAMA_HOST", "http://127.0.0.1:1")
    with pytest.raises(MontyError, match="cannot reach ollama"):
        OllamaVLM().describe([])


PROVIDERS = [
    (base.OCR, VisionOCR),
    (base.EMBED, ClipEmbedder),
    (base.DETECT, YoloWorldDetector),
    (base.TRANSCRIBE, WhisperTranscriber),
]


@pytest.mark.parametrize(("capability", "build"), PROVIDERS)
def test_a_provider_takes_its_model_id_from_the_shared_table(capability, build):
    assert build().model_id == base.model_ids()[capability]


@pytest.mark.parametrize(("capability", "build"), PROVIDERS)
def test_the_worker_keys_the_cache_as_the_direct_provider_would(
    monkeypatch, capability, build
):
    # A result computed in the worker venv and one computed in process are
    # the same result, so they have to land on the same cache key.
    monkeypatch.setattr(remote.WorkerClient, "shared", classmethod(lambda cls: object()))
    assert remote.WorkerProvider(capability).model_id == build().model_id


def test_the_worker_serves_every_operation_the_stub_asks_for():
    from monty.providers.worker import OPS

    asked = {"ocr", "embed_text", "embed_image", "detect", "transcribe"}
    asked |= {"crop", "size", "pixels", "hello"}
    assert asked <= set(OPS)
