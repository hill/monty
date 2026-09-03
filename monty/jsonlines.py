"""One JSON object per line on standard streams.

The session, the kernel and the Mentat all speak this shape, so the stream
handling, the framing and the malformed-request reply live here once.
"""

import json
import os
import sys
from collections.abc import Callable
from threading import Lock


class Stop(Exception):
    """Raised by a handler to send one last reply and end the loop."""

    def __init__(self, reply: dict | None = None):
        super().__init__("stop")
        self.reply = reply


def serve(
    handler: Callable[[object], dict | None],
    *,
    on_ready: Callable[[Callable[[dict], None]], None] | None = None,
    on_malformed: Callable[[json.JSONDecodeError], dict] | None = None,
) -> int:
    """Read a request per line, write the handler's reply per line.

    A handler answers with a reply, or with None to say nothing. on_ready
    receives the send function before the first request, so a server can
    announce itself and build state that would otherwise print to stdout.
    """
    # Stray writes to stdout (model loaders are chatty) would corrupt the
    # protocol, so it keeps a private copy of fd 1 and everything else that
    # targets stdout lands on stderr.
    protocol = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8")
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    lock = Lock()

    def send(message: dict) -> None:
        with lock:
            protocol.write(json.dumps(message, separators=(",", ":"), ensure_ascii=False) + "\n")
            protocol.flush()

    if on_ready is not None:
        on_ready(send)
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            request = json.loads(line)
        except json.JSONDecodeError as error:
            send(
                {"error": f"malformed request: {error}"}
                if on_malformed is None
                else on_malformed(error)
            )
            continue
        try:
            reply = handler(request)
        except Stop as stop:
            if stop.reply is not None:
                send(stop.reply)
            break
        if reply is not None:
            send(reply)
    return 0
