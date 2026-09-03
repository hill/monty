"""A stdio kernel so editors can drive a notebook session.

Each request is one JSON object per line on stdin. The kernel answers with
progress events followed by one result or error carrying the request id.
The artifact server runs on a loopback port so editor webviews can stream
media without the kernel embedding files into every response.
"""

import threading
from collections.abc import Callable

from . import jsonlines
from .notebook import NotebookServer, NotebookSession


class Kernel:
    def __init__(
        self,
        session: NotebookSession,
        artifact_url: Callable,
        send: Callable[[dict], None],
    ):
        self.session = session
        self.artifact_url = artifact_url
        self.send = send

    def _adopt(self, params: dict) -> None:
        source = params.get("source")
        if isinstance(source, str) and source != self.session.document.source:
            self.session.load_source(source)

    def _progress(self, request_id):
        def on_plan(cells):
            self.send({"id": request_id, "event": "plan", "cells": cells})

        def on_cell(index):
            self.send(
                {
                    "id": request_id,
                    "event": "cell",
                    "cell": self.session.cell_payload(index, self.artifact_url),
                }
            )

        return on_plan, on_cell

    def handle(self, request: dict) -> dict:
        request_id = request.get("id")
        method = request.get("method")
        params = request.get("params") or {}
        try:
            if method in {"run", "input"}:
                self._adopt(params)
                if self.session.structure_errors:
                    return {"id": request_id, "error": "\n".join(self.session.structure_errors)}
            if method == "run":
                cells = params.get("cells")
                on_plan, on_cell = self._progress(request_id)
                ran = self.session.run(
                    requested=None if cells is None else {int(index) for index in cells},
                    on_plan=on_plan,
                    on_cell=on_cell,
                )
            elif method == "input":
                on_plan, on_cell = self._progress(request_id)
                ran = self.session.set_input(
                    params["binding"], params["value"], on_plan=on_plan, on_cell=on_cell
                )
            elif method == "notebook":
                self._adopt(params)
                ran = []
            else:
                return {"id": request_id, "error": f"unknown method {method!r}"}
        except KeyError as error:
            return {"id": request_id, "error": f"unknown input {error.args[0]!r}; run its cell first"}
        except (ValueError, RuntimeError) as error:
            return {"id": request_id, "error": str(error)}
        payload = self.session.payload(self.artifact_url)
        payload["ran"] = ran
        return {"id": request_id, "result": payload}


def serve_kernel(path: str) -> None:
    kernel = None
    server = None

    def start(send) -> None:
        # The notebook and its artifact server are built here rather than
        # before serving, because loading a model is chatty and stdout is
        # only safe to write to once the protocol has moved off it.
        nonlocal kernel, server
        session = NotebookSession(path)
        server = NotebookServer(("127.0.0.1", 0), session)
        host, port = server.server_address
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://{host}:{port}"
        kernel = Kernel(session, lambda artifact: base + server.artifact_url(artifact), send)
        send({"event": "ready", "path": str(session.path), "artifacts": base})

    def handle(request: dict) -> dict:
        if request.get("method") == "shutdown":
            raise jsonlines.Stop({"id": request.get("id"), "result": {}})
        return kernel.handle(request)

    try:
        jsonlines.serve(handle, on_ready=start)
    finally:
        if server is not None:
            server.shutdown()
            server.server_close()
