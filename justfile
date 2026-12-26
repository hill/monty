default: test

repl:
    uv run monty repl

run file:
    uv run monty run {{file}}

test:
    uv run pytest -q
    just grammar-test

# Run one area of the suite, as in `just test-area schemas`.
test-area area:
    uv run pytest -q -m {{area}}

# Run the test blocks inside the .mt files themselves.
test-mt:
    uv run monty test

# Rewrite the recorded output in tests/golden. Review the diff: every line
# of it is a change to what a user sees.
test-golden:
    MONTY_GOLDEN=regen uv run pytest -q -m "golden or examples"

# sysmon is CPython's cheap tracer, and it is the difference between
# seconds and ten minutes. It cannot count branches, so `cov-branch`
# leaves it off rather than fall back to the slow one without saying so.
cov:
    COVERAGE_CORE=sysmon uv run pytest -q --cov=monty --cov-report=term-missing

cov-branch:
    uv run pytest -q --cov=monty --cov-branch --cov-report=term-missing

# Build the Rust library examples/ffi_rust.mt calls.
rust-demo:
    cd examples/rust && cargo build --release

lint:
    uv run ruff check monty tests

# The tree-sitter CLI that `just sync` installs beside the grammar, so the
# grammar recipes need no network once synced. Before a sync, bunx fetches
# the same version.
tree_sitter := if path_exists("editors/tree-sitter-monty/node_modules/.bin/tree-sitter") == "true" { "node_modules/.bin/tree-sitter" } else { "bunx tree-sitter-cli@0.25" }

# Regenerate the tree-sitter parser from grammar.js.
grammar:
    cd editors/tree-sitter-monty && {{tree_sitter}} generate

# The corpus, then every .mt file in the repo. A file that parses under
# crates/monty-syntax and not under the grammar is a grammar bug.
grammar-test: grammar
    #!/usr/bin/env bash
    set -euo pipefail
    root=$PWD
    cd editors/tree-sitter-monty
    {{tree_sitter}} test
    fail=0
    for f in $(git -C "$root" ls-files '*.mt'); do
      # The output is held rather than piped into grep, because grep -q
      # closes the pipe early and pipefail then reads the parser's SIGPIPE
      # as the failure of the test itself.
      out=$({{tree_sitter}} parse -q "$root/$f" 2>&1 || true)
      if [[ $out == *ERROR* || $out == *MISSING* ]]; then
        echo "parse failed: $f"
        fail=1
      fi
    done
    exit $fail

# Build the grammar into Helix's runtime and link the queries, both tracking
# this checkout.
helix: grammar
    #!/usr/bin/env bash
    set -euo pipefail
    runtime=~/.config/helix/runtime
    mkdir -p "$runtime/grammars"
    rm -rf "$runtime/queries/monty"
    mkdir -p "$runtime/queries"
    ln -s "$PWD/editors/tree-sitter-monty/queries" "$runtime/queries/monty"
    cc -shared -fPIC -O2 -I editors/tree-sitter-monty/src \
      editors/tree-sitter-monty/src/parser.c editors/tree-sitter-monty/src/scanner.c \
      -o "$runtime/grammars/monty.so"
    echo "add editors/helix/languages.toml to ~/.config/helix/languages.toml"

# Pull the local model weights the media providers use.
models:
    ollama pull qwen3-vl:4b
    uv run python -c "import mlx_whisper" 2>/dev/null || echo "run: uv sync --extra media"

build:
    cd packaging && uv run --group build pyinstaller --distpath ../dist --workpath ../build -y monty.spec

sync:
    uv sync --extra media --extra lsp --extra mcp
    cd editors/tree-sitter-monty && bun install

# Put monty and monty-lsp on PATH, tracking this checkout. Editable, so the
# editor's language server follows the source instead of a stale snapshot.
install:
    uv tool install --force --editable ".[lsp]"

# ── rust ───────────────────────────────────────────────────────────────────

rust-build:
    cargo build --release -p monty-cli

rust-install:
    cargo install --locked --path crates/monty-cli

# The crates, the packages' own tests and the demos, side by side.
rust-test: rust-build
    #!/usr/bin/env bash
    set -uo pipefail
    monty=$PWD/target/release/monty
    logs=$(mktemp -d)
    cargo test --workspace -q >"$logs/crates" 2>&1 & crates=$!
    "$monty" test --packages >"$logs/packages" 2>&1 & packages=$!
    (cd demos && "$monty" test && "$monty" lint && "$monty" fmt --check) >"$logs/demos" 2>&1 & demos=$!
    fail=0
    wait $crates || { cat "$logs/crates"; fail=1; }
    wait $packages || { cat "$logs/packages"; fail=1; }
    wait $demos || { cat "$logs/demos"; fail=1; }
    tail -qn 1 "$logs/packages"
    rm -r "$logs"
    exit $fail

# Write the language's words into the editors' grammars.
editor-words:
    MONTY_WRITE_EDITORS=1 cargo test -q -p monty-cli --test editors

# ── website ────────────────────────────────────────────────────────────────

# Everything the site reads out of the Python source. Committed, so a changed
# doc comment shows up as a reviewable diff.
site-data:
    uv run python scripts/build_site_data.py www/src/data

# The interpreter the browser playground unpacks, laid out like the checkout
# so `use "sys"` resolves by the ordinary search path.
site-runtime:
    uv run python scripts/build_runtime.py www/public/monty-runtime.tar.gz

# Pyodide's wasm, staged out of node_modules. 12MB, so it is never committed.
site-pyodide:
    #!/usr/bin/env bash
    set -euo pipefail
    cd www && mkdir -p public/pyodide
    cp node_modules/pyodide/{pyodide.asm.mjs,pyodide.asm.wasm,pyodide.mjs,python_stdlib.zip,pyodide-lock.json} public/pyodide/

site-deps:
    cd www && bun install

site-dev: site-data site-runtime site-pyodide
    cd www && bun run dev

site-build: site-data site-runtime site-pyodide
    cd www && bun run build
