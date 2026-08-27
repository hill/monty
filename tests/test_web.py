"""The web package, driven against loopback servers. Nothing here
touches the real network; the pure helpers (hex, base64, SHA-1, urls,
markdown) are covered by the test blocks inside web/web.mt."""

import base64
import hashlib
import socket as socketlib
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer

import pytest

from monty.errors import MontyError


class _Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def _text(self, status, body, kind="text/plain"):
        data = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/page":
            self._text(200, "<h1>Hi</h1><p>a <b>page</b></p>", "text/html; charset=utf-8")
        elif self.path == "/moved":
            self.send_response(302)
            self.send_header("Location", "/page")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif self.path == "/loop":
            self.send_response(302)
            self.send_header("Location", "/loop")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif self.path == "/chunky":
            self.send_response(200)
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for part in [b"alpha\r\nbeta", b"-gamma"]:
                self.wfile.write(f"{len(part):x}\r\n".encode() + part + b"\r\n")
            self.wfile.write(b"0\r\n\r\n")
        elif self.path == "/data":
            self._text(200, '{"name": "monty", "stars": 7}', "application/json")
        elif self.path == "/broken":
            self._text(500, "boom")
        elif self.path == "/events":
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.wfile.write(b": ignore me\ndata: one\n\nevent: tick\nid: 7\ndata: two\ndata: lines\n\n")
            self.connection.close()
        else:
            self._text(404, "lost")

    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        got = self.rfile.read(length)
        kind = self.headers.get("Content-Type")
        self._text(200, f"{len(got)} bytes of {kind}")


@pytest.fixture()
def http_port():
    server = HTTPServer(("127.0.0.1", 0), _Handler)
    port = server.server_address[1]
    worker = threading.Thread(target=server.serve_forever, daemon=True)
    worker.start()
    yield port
    server.shutdown()


def test_get_returns_the_exchange_as_data(run, http_port):
    out = run(
        f'use "web"\n'
        f'let r = web.get("http://127.0.0.1:{http_port}/page")\n'
        '[str(r.status), str(r.ok), web.header(r, "Content-Type") ?? "?", r.body]'
    )
    assert out == ["200", "true", "text/html; charset=utf-8", "<h1>Hi</h1><p>a <b>page</b></p>"]


def test_a_404_is_data_not_a_failure(run, http_port):
    out = run(f'use "web"\nlet r = web.get("http://127.0.0.1:{http_port}/nope")\n[r.ok, r.status == 404]')
    assert out == [False, True]


def test_redirects_are_followed(run, http_port):
    out = run(f'use "web"\nweb.get("http://127.0.0.1:{http_port}/moved").body')
    assert out == "<h1>Hi</h1><p>a <b>page</b></p>"


def test_a_redirect_loop_is_cut(run, http_port):
    with pytest.raises(MontyError, match="too many redirects"):
        run(f'use "web"\nweb.get("http://127.0.0.1:{http_port}/loop")')


def test_chunked_bodies_reassemble(run, http_port):
    out = run(f'use "web"\nweb.get("http://127.0.0.1:{http_port}/chunky").body')
    assert out == "alpha\r\nbeta-gamma"


def test_post_counts_bytes_not_characters(run, http_port):
    out = run(
        f'use "web"\n'
        f'web.post("http://127.0.0.1:{http_port}/in", "héllo", content_type: "text/x-demo").body'
    )
    assert out == "6 bytes of text/x-demo"


def test_json_parses_and_converts(run, http_port):
    out = run(
        f'use "web"\n'
        f'let d = web.json("http://127.0.0.1:{http_port}/data") as {{name: str, stars: num}}\n'
        "d.name + \"/\" + str(d.stars)"
    )
    assert out == "monty/7"


def test_json_refuses_a_broken_response(run, http_port):
    with pytest.raises(MontyError, match="returned 500"):
        run(f'use "web"\nweb.json("http://127.0.0.1:{http_port}/broken")')


def test_markdown_converts_the_page(run, http_port):
    out = run(f'use "web"\nweb.markdown("http://127.0.0.1:{http_port}/page")')
    assert out == "# Hi\n\na **page**"


def test_events_stream_lazily(run, http_port):
    out = run(
        f'use "web"\n'
        "let seen = []\n"
        f'for e in web.events("http://127.0.0.1:{http_port}/events") {{\n'
        '  seen = seen + [e.event + "|" + e.data + "|" + (e.id ?? "-")]\n'
        "}\n"
        "seen"
    )
    assert out == ["message|one|-", "tick|two\nlines|7"]


def test_connect_refused_is_a_failure(run):
    probe = socketlib.socket()
    probe.bind(("127.0.0.1", 0))
    unused = probe.getsockname()[1]
    probe.close()
    with pytest.raises(MontyError, match="could not connect"):
        run(f'use "web"\nweb.get("http://127.0.0.1:{unused}/", timeout: 1s)')


GUID = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def _exactly(conn, n: int) -> bytes:
    """recv gives back what it has, not what was asked for. A frame header read
    short desynchronises both sides and they then wait on each other forever."""
    out = b""
    while len(out) < n:
        chunk = conn.recv(n - len(out))
        if not chunk:
            raise AssertionError(f"socket closed after {len(out)} of {n} bytes")
        out += chunk
    return out


def _websocket_server(server):
    """Handshake, echo one message, ping, wait for the pong, close."""
    conn, _ = server.accept()
    conn.settimeout(10)
    data = b""
    while b"\r\n\r\n" not in data:
        data += conn.recv(4096)
    key = next(
        line.split(b":", 1)[1].strip()
        for line in data.split(b"\r\n")
        if line.lower().startswith(b"sec-websocket-key")
    )
    accept = base64.b64encode(hashlib.sha1(key + GUID).digest()).decode()
    conn.sendall(
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
        b"Connection: Upgrade\r\nSec-WebSocket-Accept: " + accept.encode() + b"\r\n\r\n"
    )
    head = _exactly(conn, 2)
    length = head[1] & 127
    mask = _exactly(conn, 4)
    body = _exactly(conn, length)
    message = bytes(b ^ mask[i % 4] for i, b in enumerate(body))
    conn.sendall(bytes([0x81, len(message)]) + message)
    conn.sendall(bytes([0x89, 2]) + b"hi")
    pong_head = _exactly(conn, 2)
    pong_length = pong_head[1] & 127
    pong_mask = _exactly(conn, 4)
    pong_body = _exactly(conn, pong_length)
    pong = bytes(b ^ pong_mask[i % 4] for i, b in enumerate(pong_body))
    ok = (pong_head[0] & 15) == 10 and pong == b"hi"
    conn.sendall(bytes([0x81, 4]) + b"tail")
    conn.sendall(bytes([0x88, 0]))
    conn.close()
    return ok


def test_websocket_round_trip(run):
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", 0))
    server.listen()
    server.settimeout(10)
    port = server.getsockname()[1]
    outcome = {}

    def worker():
        outcome["pong"] = _websocket_server(server)

    thread = threading.Thread(target=worker)
    thread.start()
    try:
        out = run(
            f'use "web"\n'
            f'let s = web.ws("ws://127.0.0.1:{port}/chat")\n'
            'web.ws_send(s, "héllo ws")\n'
            "let seen = []\n"
            "for m in web.ws_messages(s) {\n"
            "  seen = seen + [m]\n"
            "}\n"
            "seen"
        )
    finally:
        thread.join(timeout=5)
        server.close()
    assert out == ["héllo ws", "tail"]
    assert outcome["pong"]


def test_listen_serves_and_replies(run):
    probe = socketlib.socket()
    probe.bind(("127.0.0.1", 0))
    port = probe.getsockname()[1]
    probe.close()
    answers = {}

    def client():
        req = urllib.request.Request(
            f"http://127.0.0.1:{port}/echo",
            data="payload é".encode(),
            headers={"Content-Type": "text/plain"},
        )
        # The interpreter has to reach web.listen and bind before any of this
        # connects, and how long that takes depends on the machine. Retry
        # rather than sleep, or a slow start leaves the server in accept()
        # with nothing ever arriving.
        deadline = time.monotonic() + 30
        while True:
            try:
                with urllib.request.urlopen(req, timeout=5) as r:
                    answers["first"] = (
                        r.status,
                        r.read().decode(),
                        r.headers.get("Content-Type"),
                    )
                break
            except urllib.error.URLError:
                if time.monotonic() > deadline:
                    # Unblock accept() so the test fails on its assertions
                    # instead of hanging the whole run.
                    socketlib.create_connection(("127.0.0.1", port), timeout=5).close()
                    return
                time.sleep(0.05)
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/bye", timeout=5) as r:
            answers["second"] = (r.status, r.read().decode())

    timer = threading.Thread(target=client)
    timer.start()
    out = run(
        f'use "web"\n'
        "let served = []\n"
        f"for r in web.listen({port}) {{\n"
        '  served = served + [r.method + " " + r.path + " " + r.body]\n'
        '  if r.path == "/bye" {\n'
        '    web.reply(r, 200, "goodbye")\n'
        "    break\n"
        "  } else {\n"
        '    web.reply(r, 200, "echo: " + r.body, content_type: "text/x-served")\n'
        "  }\n"
        "}\n"
        "served"
    )
    timer.join()
    assert out == ["POST /echo payload é", "GET /bye "]
    assert answers["first"] == (200, "echo: payload é", "text/x-served")
    assert answers["second"] == (200, "goodbye")


def test_web_resolves_in_eval_without_a_use_line(capsys):
    from monty import cli

    with pytest.raises(SystemExit) as exc:
        cli.main(["-e", 'web.to_markdown("<p>hi</p>")'])
    assert exc.value.code == 0
    assert capsys.readouterr().out == '"hi"\n'


def test_web_calls_are_effectful_for_cells():
    from monty.cells import analyze_cell, parse_notebook

    document = parse_notebook('# %% one\nuse "web"\nlet r = web.get("http://example.test/")\n')
    assert analyze_cell(document.cells[0]).effectful
