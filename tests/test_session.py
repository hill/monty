"""Stateful agent sessions: Session, the JSON-lines server and MCP."""

import json
import subprocess
import sys
import types

from monty.session import Session, SessionStore


def test_bindings_persist_across_evals():
    session = Session()
    assert session.eval("let x = 20 to 40")["ok"] is True
    result = session.eval("p(x > 35)")
    assert result["ok"] is True
    assert 0 < float(result["value"]) < 0.5


def test_errors_keep_the_session_alive():
    session = Session()
    failed = session.eval("nope")
    assert failed["ok"] is False
    assert "unknown name" in failed["error"]
    assert session.eval("1 + 1")["value"] == "2"


def test_printed_output_is_captured():
    result = Session().eval('print("probe")\n2 + 2')
    assert result["printed"] == "probe\n"
    assert result["value"] == "4"


def test_packages_import_themselves():
    assert Session().eval("std.collect(std.counting(7).take(2))")["value"] == "[7, 8]"


def test_answer_is_one_compact_block():
    session = Session()
    assert session.answer('print("a")\n1 + 1') == "a\n2"
    assert "unknown name" in session.answer("nope")
    assert session.answer("let quiet = 1") == "()"


def test_store_isolates_and_resets_sessions():
    store = SessionStore()
    store.get("a").eval("let x = 1")
    assert store.get("b").eval("x")["ok"] is False
    assert store.get("a").eval("x")["value"] == "1"
    store.reset("a")
    assert store.get("a").eval("x")["ok"] is False


def test_session_process_speaks_json_lines():
    process = subprocess.Popen(
        [sys.executable, "-m", "monty.cli", "session"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    requests = [
        {"code": "let x = 2"},
        {"code": "x * 3"},
        {"session": "other", "code": "x"},
        {"reset": True},
        {"code": "x"},
    ]
    out, _ = process.communicate(
        "\n".join(json.dumps(r) for r in requests) + "\n", timeout=30
    )
    replies = [json.loads(line) for line in out.splitlines()]
    assert replies[1]["value"] == "6"
    assert replies[2]["ok"] is False
    assert replies[3]["ok"] is True
    assert replies[4]["ok"] is False


def test_non_object_json_gets_a_polite_reply():
    process = subprocess.run(
        [sys.executable, "-m", "monty.cli", "session"],
        input='"just a string"\n{"code": "1 + 1"}\n',
        capture_output=True, text=True, timeout=30, check=False,
    )
    replies = [json.loads(line) for line in process.stdout.splitlines()]
    assert process.returncode == 0
    assert replies[0]["ok"] is False
    assert "JSON object" in replies[0]["error"]
    assert replies[1]["value"] == "2"


def test_mcp_exposes_the_static_mentat(monkeypatch, tmp_path):
    tools = {}

    class FakeMCP:
        def __init__(self, _name):
            pass

        def tool(self):
            def register(function):
                tools[function.__name__] = function
                return function

            return register

        def run(self):
            pass

    fastmcp = types.ModuleType("mcp.server.fastmcp")
    fastmcp.FastMCP = FakeMCP
    server = types.ModuleType("mcp.server")
    server.fastmcp = fastmcp
    mcp = types.ModuleType("mcp")
    mcp.server = server
    monkeypatch.setitem(sys.modules, "mcp", mcp)
    monkeypatch.setitem(sys.modules, "mcp.server", server)
    monkeypatch.setitem(sys.modules, "mcp.server.fastmcp", fastmcp)
    (tmp_path / "main.mt").write_text("fn answer() -> num { return ? }\n")

    from monty.session import serve_mcp

    assert serve_mcp() == 0
    reply = tools["monty_ask"](
        {"ask": "holes", "path": "main.mt"}, root=str(tmp_path)
    )

    assert reply["ok"] is True
    assert reply["holes"][0]["required"] == "num"
