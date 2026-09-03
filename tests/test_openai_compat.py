from monty.providers.openai_compat import OpenAICompatVLM


def test_provider_identity_includes_the_server(monkeypatch):
    monkeypatch.setenv("MONTY_VLM", "vision")
    first = OpenAICompatVLM("http://localhost:8000/v1")
    second = OpenAICompatVLM("http://localhost:9000/v1")
    assert first.model_id != second.model_id
