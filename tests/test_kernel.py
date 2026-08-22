import json
import subprocess
import sys

from monty.kernel import Kernel
from monty.notebook import NotebookSession

NOTEBOOK = """# %% [markdown] intro
# # Kernel

# %% controls
let cutoff = slider(0, 1, value: 0.5, step: 0.1)
cutoff

# %% result
prob(gauss(0, 1) > cutoff)
"""


def make_kernel(tmp_path, source=NOTEBOOK):
    path = tmp_path / "analysis.monty"
    path.write_text(source)
    sent = []
    kernel = Kernel(NotebookSession(path), lambda artifact: "/artifact", sent.append)
    return kernel, sent


def test_run_streams_plan_and_cells_before_the_result(tmp_path):
    kernel, sent = make_kernel(tmp_path)

    response = kernel.handle({"id": 1, "method": "run", "params": {"cells": [2]}})

    assert [message["event"] for message in sent] == ["plan", "cell", "cell"]
    assert sent[0]["cells"] == [1, 2]
    assert sent[1]["cell"]["index"] == 1
    assert response["result"]["ran"] == [1, 2]
    assert response["result"]["cells"][2]["status"] == "ready"
    assert response["result"]["cells"][2]["outputs"][0]["data"]["text/plain"]


def test_run_adopts_unsaved_editor_source(tmp_path):
    kernel, _ = make_kernel(tmp_path)
    edited = NOTEBOOK.replace("prob(gauss(0, 1) > cutoff)", "1 + 1")

    response = kernel.handle(
        {"id": 2, "method": "run", "params": {"source": edited, "cells": [2]}}
    )

    assert response["result"]["ran"] == [2]
    assert response["result"]["cells"][2]["outputs"][0]["data"]["text/plain"] == "2"


def test_input_reruns_pure_dependents(tmp_path):
    kernel, sent = make_kernel(tmp_path)
    kernel.handle({"id": 1, "method": "run", "params": {}})
    sent.clear()

    response = kernel.handle(
        {"id": 2, "method": "input", "params": {"binding": "cutoff", "value": 0.9}}
    )

    assert response["result"]["ran"] == [1, 2]
    slider = response["result"]["cells"][1]["outputs"][0]["data"]
    assert slider["application/vnd.monty.input+json"]["value"] == 0.9


def test_unknown_input_and_method_are_errors(tmp_path):
    kernel, _ = make_kernel(tmp_path)

    missing = kernel.handle({"id": 1, "method": "input", "params": {"binding": "x", "value": 1}})
    unknown = kernel.handle({"id": 2, "method": "teleport"})

    assert "unknown input" in missing["error"]
    assert "unknown method" in unknown["error"]


def test_kernel_process_speaks_json_lines(tmp_path):
    path = tmp_path / "analysis.monty"
    path.write_text("# %% one\n1 + 1\n")
    process = subprocess.Popen(
        [sys.executable, "-m", "monty.cli", "kernel", str(path)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        ready = json.loads(process.stdout.readline())
        assert ready["event"] == "ready"
        assert ready["artifacts"].startswith("http://127.0.0.1:")
        process.stdin.write(json.dumps({"id": 1, "method": "run", "params": {}}) + "\n")
        process.stdin.flush()
        messages = []
        while True:
            message = json.loads(process.stdout.readline())
            messages.append(message)
            if "result" in message or "error" in message:
                break
        assert messages[-1]["result"]["cells"][0]["outputs"][0]["data"]["text/plain"] == "2"
        process.stdin.write(json.dumps({"id": 2, "method": "shutdown"}) + "\n")
        process.stdin.flush()
        process.stdin.close()
        assert process.wait(timeout=10) == 0
    finally:
        if process.poll() is None:
            process.kill()


def test_structure_errors_fail_the_request(tmp_path):
    kernel, sent = make_kernel(tmp_path, "# %% a\n1\n# %% a\n2\n")

    response = kernel.handle({"id": 1, "method": "run", "params": {}})

    assert "duplicate cell name" in response["error"]
    assert sent == []
