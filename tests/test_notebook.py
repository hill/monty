import json
import threading
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import pytest

from monty.errors import MontyError
from monty.notebook import ArtifactStore, NotebookServer, NotebookSession, export_notebook

NOTEBOOK = """# %% [markdown] intro
# # Interactive distribution

# %% controls
let cutoff = slider(0, 1, value: 0.5, step: 0.1, label: "Cutoff")
cutoff

# %% result
let probability = prob(gauss(0, 1) > cutoff)
probability

# %% expensive
let picture = image("missing.png")
picture
"""


def test_session_runs_dependencies_and_renders_inputs(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text(NOTEBOOK)
    session = NotebookSession(path)

    session.run({2})
    payload = session.payload(lambda _artifact: "/artifact")

    assert payload["cells"][0]["status"] == "ready"
    assert payload["cells"][1]["status"] == "ready"
    assert payload["cells"][2]["status"] == "ready"
    assert payload["cells"][3]["status"] == "stale"
    slider = payload["cells"][1]["outputs"][0]["data"]["application/vnd.monty.input+json"]
    assert slider["binding"] == "cutoff"
    assert slider["value"] == 0.5


def test_session_opens_invalid_source_for_editing(tmp_path):
    path = tmp_path / "broken.mt"
    path.write_text("# %% broken\nlet value =\n")

    session = NotebookSession(path)
    payload = session.payload(lambda _artifact: "")

    assert payload["cells"][0]["status"] == "error"
    assert "unexpected end" in payload["cells"][0]["error"]
    assert payload["cells"][0]["source"] == "let value =\n"


def test_input_updates_pure_descendants_but_not_effectful_ones(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text(NOTEBOOK)
    session = NotebookSession(path)
    session.run({2})

    session.set_input("cutoff", 0.9)
    payload = session.payload(lambda _artifact: "/artifact")

    slider = payload["cells"][1]["outputs"][0]["data"]["application/vnd.monty.input+json"]
    assert slider["value"] == 0.9
    assert payload["cells"][2]["status"] == "ready"
    assert payload["cells"][3]["status"] == "stale"


def test_model_operations_report_computed_and_cached_provenance(tmp_path):
    image = tmp_path / "street.png"
    image.write_bytes(b"image")
    path = tmp_path / "analysis.mt"
    path.write_text(f'# %% detection\nimage("{image}").find("car")\n')
    session = NotebookSession(path)

    session.run()
    first = session.payload(lambda _artifact: "")["cells"][0]["operations"]
    session.run()
    second = session.payload(lambda _artifact: "")["cells"][0]["operations"]

    assert first[0]["status"] == "computed"
    assert second[0]["status"] == "cached"
    assert first[0]["operation"] == "detect"
    assert "/" not in first[0]["input"]


def test_input_updates_a_pure_descendant_with_an_independent_dependency(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text(
        """# %% input
let cutoff = slider(0, 1, value: 0.5)
cutoff
# %% samples
let measurements = gauss(0.6, 0.1)
measurements
# %% result
prob(measurements > cutoff)
"""
    )
    session = NotebookSession(path)
    session.run()

    session.set_input("cutoff", 0.9)

    assert all(state.status == "ready" for state in session.states)


def test_stochastic_cell_is_independent_of_unrelated_execution_order(tmp_path):
    path = tmp_path / "random.mt"
    path.write_text(
        """# %% unrelated
gauss(100, 20)
# %% result
gauss(0, 1)
"""
    )
    session = NotebookSession(path)
    session.run({1})
    alone = session.payload(lambda _artifact: "")["cells"][1]["outputs"][0]

    session.run()
    after_unrelated = session.payload(lambda _artifact: "")["cells"][1]["outputs"][0]

    assert (
        alone["data"]["application/vnd.monty.distribution+json"]["summary"]
        == after_unrelated["data"]["application/vnd.monty.distribution+json"]["summary"]
    )


def test_save_is_minimal_and_rejects_external_changes(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text(NOTEBOOK)
    session = NotebookSession(path)
    revision = session.document.revision

    session.save_cells({1: "let cutoff = slider(0, 1, value: 0.7)\ncutoff"}, revision)

    updated = path.read_text()
    assert "value: 0.7" in updated
    assert session.document.cells[0].display_source == "# Interactive distribution"

    with pytest.raises(RuntimeError, match="changed on disk"):
        session.save_cells({1: "cutoff"}, revision)


def test_save_multiple_code_and_markdown_cells(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text(NOTEBOOK)
    session = NotebookSession(path)

    session.save_cells(
        {
            0: "# Updated title",
            1: "let cutoff = slider(0, 1, value: 0.3)\ncutoff",
        },
        session.document.revision,
    )

    source = path.read_text()
    assert "# # Updated title" in source
    assert "value: 0.3" in source
    assert "# %% result" in source


def test_running_unsaved_text_does_not_write_the_file(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text("# %% one\nlet x = 1\nx\n")
    session = NotebookSession(path)
    revision = session.saved_revision

    session.adopt({0: "let x = 2\nx"}, revision)
    session.run()

    assert path.read_text() == "# %% one\nlet x = 1\nx\n"
    assert session.states[0].outputs[0].data["text/plain"] == "2"

    session.save_cells({}, revision)

    assert "let x = 2" in path.read_text()


def test_the_browser_runs_unsaved_text_and_saves_only_on_request(tmp_path):
    path = tmp_path / "analysis.mt"
    original = "# %% one\nlet x = 1\nx\n"
    path.write_text(original)
    session = NotebookSession(path)
    server = NotebookServer(("127.0.0.1", 0), session)
    thread = threading.Thread(target=server.serve_forever)
    thread.start()

    def post(endpoint, body):
        request = Request(
            f"http://127.0.0.1:{server.server_port}{endpoint}",
            data=json.dumps(body).encode(),
            headers={
                "Content-Type": "application/json",
                "X-Monty-Token": server.access_token,
            },
            method="POST",
        )
        with urlopen(request) as response:
            if response.headers.get("Content-Type", "").startswith("application/x-ndjson"):
                # A run streams a line per cell and ends with the notebook.
                lines = [line for line in response.read().decode().splitlines() if line.strip()]
                return json.loads(lines[-1])["notebook"]
            return json.load(response)

    try:
        ran = post(
            "/api/run",
            {"cell": 0, "sources": {"0": "let x = 2\nx"}, "revision": session.saved_revision},
        )
        assert path.read_text() == original
        assert ran["cells"][0]["outputs"][0]["data"]["text/plain"] == "2"

        post("/api/save", {"sources": {}, "revision": ran["revision"]})

        assert "let x = 2" in path.read_text()
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def test_export_is_plain_html_and_does_not_modify_source(tmp_path):
    source = "# %% value\nhist(bernoulli(0.8))\n"
    path = tmp_path / "report.mt"
    path.write_text(source)

    output = export_notebook(path)

    assert path.read_text() == source
    html = output.read_text()
    assert "application/vnd.monty.distribution+json" in html
    assert "Run all" not in html


def test_export_fails_instead_of_publishing_cell_errors(tmp_path):
    path = tmp_path / "broken.mt"
    path.write_text("# %% broken\nunknown_name\n")

    with pytest.raises(MontyError, match="cannot export"):
        export_notebook(path)

    assert not path.with_suffix(".html").exists()


# running cells


def test_running_a_cell_that_does_not_exist(tmp_path):
    path = tmp_path / "analysis.mt"
    path.write_text(NOTEBOOK)
    session = NotebookSession(path)

    with pytest.raises(ValueError, match="unknown cell"):
        session.run({9})
    with pytest.raises(ValueError, match="unknown cell"):
        session.run({"controls"})


def test_a_structure_error_stops_every_cell(tmp_path):
    path = tmp_path / "clash.mt"
    path.write_text("# %% first\nlet x = 1\n# %% second\nlet x = 2\n")
    session = NotebookSession(path)
    planned, settled = [], []

    assert session.run() == [0]
    ran = session.run(on_plan=planned.append, on_cell=settled.append)

    assert ran == [0] and planned == [[0]] and settled == [0]
    assert session.states[0].status == "error"
    assert "defined by both cell 0 and cell 1" in session.states[0].error


def test_a_cell_error_blocks_the_cells_after_it(tmp_path):
    path = tmp_path / "broken.mt"
    path.write_text("# %% first\nunknown_name\n# %% second\nlet y = 2\ny\n")
    session = NotebookSession(path)
    planned, settled = [], []

    session.run()
    session.run(on_plan=planned.append, on_cell=settled.append)

    assert planned == [[0, 1]]
    assert settled == [0, 1]
    assert session.states[0].status == "error"
    assert session.states[1].status == "blocked"
    assert session.states[1].error == "blocked by an earlier cell error"


def test_what_a_cell_prints_is_an_output_of_its_own(tmp_path):
    path = tmp_path / "printed.mt"
    path.write_text('# %% talk\nprint("hello")\nprint("again")\n42\n')
    session = NotebookSession(path)

    session.run()

    outputs = session.states[0].outputs
    assert outputs[0].data["text/plain"] == "hello\nagain"
    assert outputs[0].metadata == {"stream": "stdout"}
    assert outputs[1].data["text/plain"] == "42"


def test_a_cell_that_ends_in_a_binding_has_nothing_to_show(tmp_path):
    path = tmp_path / "quiet.mt"
    path.write_text("# %% quiet\nlet x = 1\n")
    session = NotebookSession(path)

    session.run()

    assert session.states[0].status == "ready"
    assert session.states[0].outputs == []


def test_a_cell_that_fails_in_a_way_monty_does_not_model(tmp_path):
    path = tmp_path / "deep.mt"
    path.write_text("# %% deep\nfn f(n: num) -> num {\n  return f(n + 1)\n}\nf(1)\n")
    session = NotebookSession(path)

    session.run()

    assert session.states[0].status == "error"
    assert "recursion" in session.states[0].error


def test_artifact_store_uses_opaque_stable_tokens(tmp_path):
    path = tmp_path / "secret.png"
    path.write_bytes(b"png")
    store = ArtifactStore()
    from monty.display import Artifact

    token = store.register(Artifact(str(path), "image/png"))

    assert "/" not in token
    assert store.get(token).path == str(path.resolve())


def test_local_server_requires_a_token_and_supports_artifact_ranges(tmp_path):
    image = tmp_path / "frame.png"
    image.write_bytes(b"image-bytes")
    source = tmp_path / "media.mt"
    source.write_text(f'# %% image\nimage("{image}")\n')
    session = NotebookSession(source)
    session.run()
    server = NotebookServer(("127.0.0.1", 0), session)
    thread = threading.Thread(target=server.serve_forever)
    thread.start()
    base = f"http://127.0.0.1:{server.server_port}"

    try:
        with pytest.raises(HTTPError) as unauthorized:
            urlopen(f"{base}/api/notebook")
        assert unauthorized.value.code == 403

        with urlopen(f"{base}/api/notebook?token={server.access_token}") as response:
            payload = json.load(response)
        artifact = payload["cells"][0]["outputs"][0]["data"][
            "application/vnd.monty.image+json"
        ]["artifact"]["url"]

        request = Request(f"{base}{artifact}", headers={"Range": "bytes=1-4"})
        with urlopen(request) as response:
            assert response.status == 206
            assert response.headers["Content-Range"] == "bytes 1-4/11"
            assert response.read() == b"mage"

        suffix = Request(f"{base}{artifact}", headers={"Range": "bytes=-5"})
        with urlopen(suffix) as response:
            assert response.read() == b"bytes"

        malformed = Request(f"{base}{artifact}", headers={"Range": "words=1-2"})
        with pytest.raises(HTTPError) as invalid:
            urlopen(malformed)
        assert invalid.value.code == 416

        source.write_text(source.read_text() + "# external edit\n")
        reload_request = Request(
            f"{base}/api/reload",
            data=b"{}",
            headers={
                "Content-Type": "application/json",
                "X-Monty-Token": server.access_token,
            },
            method="POST",
        )
        with urlopen(reload_request) as response:
            reloaded = json.load(response)
        assert "# external edit" in reloaded["cells"][0]["source"]
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def test_no_frontend_separates_words_with_a_mid_dot():
    """The notebook and the VS Code renderer write status as words, with
    commas between them, rather than the mid dot character."""
    from pathlib import Path

    root = Path(__file__).resolve().parent.parent
    for source in (root / "monty" / "notebook.py", root / "editors" / "vscode" / "renderer.js"):
        assert "\u00b7" not in source.read_text(), source


def test_markdown_cells_render_links_and_inline_code():
    from monty.notebook import notebook_page

    page = notebook_page().decode()
    assert "<a href=" in page
    assert "<code>$1</code>" in page


def test_restructure_writes_the_file_and_keeps_unsaved_edits(tmp_path):
    from monty.notebook import NotebookSession

    path = tmp_path / "n.mt"
    path.write_text("# %% one\nlet a = 1\n# %% two\na\n")
    session = NotebookSession(path)
    revision = session.document.revision
    inserted = session.restructure({0: "let a = 2\n"}, revision, {"op": "insert", "after": 0, "kind": "markdown"})
    assert inserted == 1
    assert path.read_text() == "# %% one\nlet a = 2\n# %% [markdown]\n# \n\n# %% two\na\n"
    session.restructure({}, session.document.revision, {"op": "rename", "index": 1, "name": "note"})
    assert "# %% [markdown] note\n" in path.read_text()
    session.restructure({}, session.document.revision, {"op": "delete", "index": 1})
    assert path.read_text() == "# %% one\nlet a = 2\n# %% two\na\n"


def test_the_terminal_reads_the_notebook_and_leaves_it_alone(tmp_path):
    from monty.notebook import NotebookSession

    path = tmp_path / "n.mt"
    path.write_text("# %% one\nlet a = 40\n")
    session = NotebookSession(path)
    session.run()
    found = session.scratch("let b = a + 2\nprint(b)\nb * 2")
    assert found["error"] is None
    assert [bundle.data["text/plain"] for bundle in found["outputs"]] == ["42", "84"]
    assert "b" not in session.interpreter.globals.vars
    assert "b" not in session.interpreter.checker.module
    assert session.scratch("nope")["error"].startswith("error")


def test_a_text_cell_carries_its_typst_maths(tmp_path):
    import shutil

    import pytest

    from monty.notebook import NotebookSession

    if shutil.which("typst") is None:
        pytest.skip("typst is not installed")
    path = tmp_path / "n.mt"
    path.write_text("# %% [markdown] note\n# Energy is $E = m c^2$ and\n#\n# $$ integral_0^1 x dif x $$\n")
    session = NotebookSession(path)
    payload = session.cell_payload(0, lambda artifact: "")
    assert set(payload["math"]) == {"$E = m c^2", "$$integral_0^1 x dif x"}
    assert all(image.startswith("<svg") for image in payload["math"].values())


def test_the_terminal_runs_the_notebook_when_nothing_has(tmp_path):
    from monty.notebook import NotebookSession

    path = tmp_path / "n.mt"
    path.write_text("# %% one\nlet a = 40\n")
    session = NotebookSession(path)
    found = session.scratch("a + 2")
    assert found["error"] is None
    assert [bundle.data["text/plain"] for bundle in found["outputs"]] == ["42"]


def test_the_terminal_completes_names_from_the_notebook(tmp_path):
    from monty.notebook import NotebookSession

    path = tmp_path / "n.mt"
    path.write_text("# %% one\nlet crowd = 40\nlet receipt = {vendor: \"a\", total: 2}\n")
    session = NotebookSession(path)
    assert "crowd" in session.complete("cr", "cr")
    assert set(session.complete("", "receipt.")) >= {"total", "vendor"}
