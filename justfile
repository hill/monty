default: test

repl:
    uv run monty repl

run file:
    uv run monty run {{file}}

test:
    uv run pytest -q

lint:
    uv run ruff check monty tests

# Pull the local model weights the media providers use.
models:
    ollama pull qwen3-vl:4b
    uv run python -c "import mlx_whisper" 2>/dev/null || echo "run: uv sync --extra media"

build:
    cd packaging && uv run --group build pyinstaller --distpath ../dist --workpath ../build -y monty.spec

sync:
    uv sync --extra media --extra lsp
