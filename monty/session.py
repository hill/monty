"""Agent services for stateful evaluation and static analysis.

One interpreter lives in each evaluation session. `monty session` speaks
JSON lines over standard streams. `monty mcp` serves evaluation beside the
static Mentat without mixing their safety boundaries.
"""

import os
import sys
from contextlib import nullcontext, redirect_stdout
from io import StringIO
from pathlib import Path
from threading import Lock

from . import jsonlines
from .display import render
from .errors import MontyError
from .interp import Interpreter

# Inline code, a REPL entry and a session probe all belong to no file, and
# they resolve a relative `use` against the working directory.
ENTRY_PATH = Path("-")


def run_once(
    interpreter: Interpreter, code: str, *, capture: bool = True
) -> tuple[str | None, str, str | None]:
    """Run one entry. Returns (the trailing value as text, what it printed,
    the error), where the value is None for an entry that ends in a statement
    and the error is None for one that ran to the end.

    With capture off the program's output goes straight to stdout as it runs
    and the printed text comes back empty, which is what a one-shot command
    wants. KeyboardInterrupt is left to the caller, because a REPL keeps its
    bindings where a one-shot command dies.
    """
    output = StringIO()
    try:
        with redirect_stdout(output) if capture else nullcontext():
            result = interpreter.run(code, autouse=True)
    except MontyError as error:
        return None, output.getvalue(), error.render()
    except BrokenPipeError:
        # The reader of our output has gone. That belongs to whoever owns
        # the process, not to one entry.
        raise
    except Exception as error:
        if os.environ.get("MONTY_DEBUG"):
            raise
        return None, output.getvalue(), f"error: {error}"
    return (None if result is None else render(result).text), output.getvalue(), None


class Session:
    def __init__(self):
        self.interpreter = Interpreter(path=Path.cwd() / ENTRY_PATH)

    def eval(self, code: str) -> dict:
        try:
            value, printed, error = run_once(self.interpreter, code)
        except KeyboardInterrupt:
            # One interrupted probe must not cost every session its state.
            return {"ok": False, "error": "interrupted", "printed": ""}
        if error is not None:
            return {"ok": False, "error": error, "printed": printed}
        return {"ok": True, "value": value, "printed": printed}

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
    store = SessionStore()

    def handle(request) -> dict:
        if not isinstance(request, dict):
            return {"ok": False, "error": "a request is a JSON object", "printed": ""}
        name = str(request.get("session", "default"))
        if request.get("reset"):
            store.reset(name)
            return {"ok": True, "value": None, "printed": ""}
        return store.get(name).eval(str(request.get("code", "")))

    jsonlines.serve(
        handle,
        on_malformed=lambda error: {
            "ok": False,
            "error": f"malformed request: {error}",
            "printed": "",
        },
    )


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
