default: test

repl:
    uv run monty repl

run file:
    uv run monty run {{file}}

test:
    uv run pytest -q

# Run one area of the suite, as in `just test-area schemas`.
test-area area:
    uv run pytest -q -m {{area}}

# Run the test blocks inside the .mt files themselves.
test-mt:
    uv run monty test

# Build the Rust library examples/ffi_rust.mt calls.
rust-demo:
    cd examples/rust && cargo build --release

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

# Put monty and monty-lsp on PATH, tracking this checkout. Editable, so the
# editor's language server follows the source instead of a stale snapshot.
install:
    uv tool install --force --editable ".[lsp]"
