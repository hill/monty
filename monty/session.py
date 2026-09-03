"""Agent services for stateful evaluation and static analysis.

One interpreter lives in each evaluation session. `monty session` speaks
JSON lines over standard streams. `monty mcp` serves evaluation beside the
static Mentat without mixing their safety boundaries.
"""

import json
import os
import sys
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from threading import Lock

from .display import render
from .errors import MontyError
from .interp import Interpreter


class Session:
    def __init__(self):
            self.interpreter = Interpreter(path=Path.cwd() / "-")

    def eval(self, code: str) -> dict:
        output = StringIO()
        try:
            with redirect_stdout(output):
                result = self.interpreter.run(code, autouse=True)
        except MontyError as error:
            return {"ok": False, "error": error.render(), "printed": output.getvalue()}
        except KeyboardInterrupt:
            # One interrupted probe must not cost every session its state.
            return {"ok": False, "error": "interrupted", "printed": output.getvalue()}
        except Exception as error:  # noqa: BLE001 - a session survives its inputs
            return {"ok": False, "error": f"error: {error}", "printed": output.getvalue()}
        return {
            "ok": True,
            "value": None if result is None else render(result).text,
            "printed": output.getvalue(),
        }

    def answer(self, code: str) -> str:
        """The eval result as one compact block of text for an agent."""
        result = self.eval(code)
        parts = []
        if result["printed"]:
            parts.append(result["printed"].rstrip("\n"))
        if not result["ok"]:
            parts.append(result["error"])
        elif result["value"] is not None:
            parts.append(result["value"])
        return "\n".join(parts) if parts else "()"


class SessionStore:
    def __init__(self):
        self.sessions: dict[str, Session] = {}

    def get(self, name: str) -> Session:
        return self.sessions.setdefault(name, Session())

    def reset(self, name: str) -> None:
        self.sessions.pop(name, None)


def serve_session() -> None:
    """JSON lines on stdio: {"code": ..., "session": ..., "reset": ...} in,
    {"ok": ..., "value": ..., "printed": ...} out, one line each way."""
    # Stray writes to stdout would corrupt the protocol, so it keeps a
    # private copy of fd 1 and everything else lands on stderr.
    protocol = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8")
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())

    def send(message: dict) -> None:
        protocol.write(json.dumps(message) + "\n")
        protocol.flush()

    store = SessionStore()
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            request = json.loads(line)
        except json.JSONDecodeError as error:
            send({"ok": False, "error": f"malformed request: {error}", "printed": ""})
            continue
        if not isinstance(request, dict):
            send({"ok": False, "error": "a request is a JSON object", "printed": ""})
            continue
        name = str(request.get("session", "default"))
        if request.get("reset"):
            store.reset(name)
            send({"ok": True, "value": None, "printed": ""})
            continue
        send(store.get(name).eval(str(request.get("code", ""))))


def serve_mcp() -> int:
    """An MCP server for stateful evaluation and static Mentat queries."""
    try:
        from mcp.server.fastmcp import FastMCP
    except ImportError:
        print(
            "error: the python package 'mcp' is not installed\n  try: uv sync --extra mcp",
            file=sys.stderr,
        )
        return 1

    store = SessionStore()
    mentats = {}
    mentat_lock = Lock()
    server = FastMCP("monty")

    @server.tool()
    def monty_eval(code: str, session: str = "default") -> str:
        """Evaluate monty code. Bindings persist within a session, the
        trailing expression prints canonically, and bare package names
        import themselves. Use for calculation, estimates (20 to 40),
        typed JSON reading and quick probes."""
        return store.get(session).answer(code)

    @server.tool()
    def monty_reset(session: str = "default") -> str:
        """Drop a session's bindings and start fresh."""
        store.reset(session)
        return f"session {session!r} reset"

    @server.tool()
    def monty_ask(request: dict, root: str = ".") -> dict:
        """Ask Monty's static Mentat about types, holes, definitions,
        dependencies, semantic changes or edit impact. This never runs
        Monty code. Pass the project root separately from the request."""
        from .mentat import Mentat

        project = str(Path(root).resolve())
        with mentat_lock:
            mentat = mentats.setdefault(project, Mentat(project))
        return mentat.ask(request)

    server.run()
    return 0
