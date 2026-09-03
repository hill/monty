"""String decomposition and lazy streams: lines, split, stdin, tail, watch."""

import io
import threading
import time

import pytest
from conftest import errors

from monty.errors import MontyError

# lines and split


def test_lines(run):
    assert run('"one\\ntwo\\nthree".lines()') == ["one", "two", "three"]
    assert run('"".lines()') == []


def test_split(run):
    assert run('"a,b,c".split(",")') == ["a", "b", "c"]
    assert run('"a::b".split("::")') == ["a", "b"]


def test_split_wants_a_separator(run):
    with pytest.raises(MontyError, match="non-empty separator"):
        run('"abc".split("")')


def test_string_method_types():
    src = (
        "fn size(s: str) -> num {\n  return len(s)\n}\n"
        'let n = "a,b".split(",").map(size)'
    )
    assert errors(src) == []
    assert "split wants (separator: str)" in errors('"a".split()')[0]
    assert "lines takes no arguments" in errors('"a".lines(1)')[0]


# streams


def test_stdin_streams_lines(run, monkeypatch):
    monkeypatch.setattr("sys.stdin", io.StringIO("alpha\nbeta\ngamma\n"))
    src = (
        "let got = []\n"
        "for line in stdin() {\n"
        "  got = got + [line]\n"
        "}\n"
        "got"
    )
    assert run(src) == ["alpha", "beta", "gamma"]


def test_take_bounds_a_stream(run, monkeypatch):
    monkeypatch.setattr("sys.stdin", io.StringIO("a\nb\nc\n"))
    src = (
        "let got = []\n"
        "for line in stdin().take(2) {\n"
        "  got = got + [line]\n"
        "}\n"
        "got"
    )
    assert run(src) == ["a", "b"]


def test_stream_repr(run, monkeypatch):
    monkeypatch.setattr("sys.stdin", io.StringIO(""))
    value = run("stdin()")
    assert value.monty_repr() == "<stream stdin>"


def test_watch_yields_existing_files_first(run, tmp_path):
    (tmp_path / "a.jpg").write_bytes(b"")
    (tmp_path / "b.jpg").write_bytes(b"")
    src = (
        "let got = []\n"
        f'for path in watch("{tmp_path}/*.jpg").take(2) {{\n'
        "  got = got + [path]\n"
        "}\n"
        "len(got)"
    )
    assert run(src) == 2.0


def test_tail_follows_appends(run, tmp_path):
    log = tmp_path / "live.log"
    log.write_text("history\n")  # before the tail starts; not yielded

    def append_later():
        time.sleep(0.4)
        with open(log, "a") as f:
            f.write("fresh\n")

    writer = threading.Thread(target=append_later)
    writer.start()
    src = (
        "let got = []\n"
        f'for line in tail("{log}").take(1) {{\n'
        "  got = got + [line]\n"
        "}\n"
        "got"
    )
    try:
        assert run(src) == ["fresh"]
    finally:
        writer.join()


def test_tail_wants_an_existing_file(run):
    with pytest.raises(MontyError, match="no such file"):
        run('tail("nope.log")')


def test_stream_types_check():
    assert errors('for line in stdin() { print(line + "!") }') == []
    assert errors('fn f(s: Stream[str]) -> Stream[str] { return s.take(3) }') == []
    assert "cannot loop over" not in " ".join(errors("for x in tail(\"a.log\") { }"))


def test_streams_are_not_lists():
    assert "len wants" in errors("len(stdin())")[0]
    assert "take wants a count" in errors('stdin().take("x")\n')[0] or "take" in errors('stdin().take("x")')[0]


# generators


def test_generator_yields_a_stream(run):
    src = (
        "fn firsts(words: str[]) -> Stream[str] {\n"
        "  for w in words {\n"
        "    if len(w) > 0 {\n"
        "      yield w[0]\n"
        "    }\n"
        "  }\n"
        "}\n"
        "let got = []\n"
        'for c in firsts(["alpha", "", "beta"]) {\n'
        "  got = got + [c]\n"
        "}\n"
        "got"
    )
    assert run(src) == ["a", "b"]


def test_generator_return_type_is_inferred(run):
    src = (
        "fn doubles(xs: num[]) {\n"
        "  for x in xs {\n"
        "    yield x * 2\n"
        "  }\n"
        "}\n"
        "let got = []\n"
        "for x in doubles([1, 2]) {\n"
        "  got = got + [x]\n"
        "}\n"
        "got"
    )
    assert run(src) == [2.0, 4.0]


def test_generators_compose_and_take(run):
    src = (
        "fn shout(s: Stream[str]) -> Stream[str] {\n"
        "  for x in s {\n"
        '    yield x + "!"\n'
        "  }\n"
        "}\n"
        "fn source(xs: str[]) -> Stream[str] {\n"
        "  for x in xs {\n"
        "    yield x\n"
        "  }\n"
        "}\n"
        "let got = []\n"
        'for x in shout(source(["a", "b", "c"])).take(2) {\n'
        "  got = got + [x]\n"
        "}\n"
        "got"
    )
    assert run(src) == ["a!", "b!"]


def test_standard_map_stream_may_change_the_element_type(run):
    src = """fn counting(from: num) -> Stream[num] {
  let n = from
  while true {
    yield n
    n = n + 1
  }
}
let words = counting(1).map(fn(n: num) -> str { return str(n) })
words.take(2).collect()
"""
    assert run(src) == ["1", "2"]


def test_generator_is_lazy(run, capsys):
    src = (
        "fn noisy(xs: num[]) -> Stream[num] {\n"
        "  for x in xs {\n"
        '    print("pulled", x)\n'
        "    yield x\n"
        "  }\n"
        "}\n"
        "let s = noisy([1, 2, 3])\n"
        'print("created")\n'
        "for x in s.take(1) {\n"
        "  print(x)\n"
        "}"
    )
    run(src)
    out = capsys.readouterr().out.splitlines()
    assert out == ["created", "pulled 1", "1"]


def test_generator_stops_at_bare_return(run):
    src = (
        "fn until_stop(xs: str[]) -> Stream[str] {\n"
        "  for x in xs {\n"
        '    if x == "stop" {\n'
        "      return\n"
        "    }\n"
        "    yield x\n"
        "  }\n"
        "}\n"
        "let got = []\n"
        'for x in until_stop(["a", "stop", "b"]) {\n'
        "  got = got + [x]\n"
        "}\n"
        "got"
    )
    assert run(src) == ["a"]


def test_yield_outside_a_function_is_an_error():
    assert "yield outside a function" in errors("yield 1")[0]


def test_generator_cannot_return_a_value():
    src = "fn g(xs: num[]) {\n  yield 1\n  return 2\n}"
    assert "bare return" in errors(src)[0]


def test_generator_annotation_must_be_stream():
    src = "fn g(xs: num[]) -> num {\n  yield 1\n}"
    assert "returns Stream[T]" in errors(src)[0]


def test_yield_type_checks_against_annotation():
    src = 'fn g(xs: num[]) -> Stream[str] {\n  yield 1\n}'
    assert "yield wants str" in errors(src)[0]


def test_anonymous_generator(run):
    src = (
        "let g = fn(xs: num[]) { for x in xs { yield x + 1 } }\n"
        "let got = []\n"
        "for x in g([1, 2]) {\n"
        "  got = got + [x]\n"
        "}\n"
        "got"
    )
    assert run(src) == [2.0, 3.0]


def test_yield_formats():
    from monty.format import format_source

    src = (
        "fn firsts(words: str[]) -> Stream[str] {\n"
        "  for w in words {\n"
        "    yield w[0]\n"
        "  }\n"
        "}\n"
    )
    assert format_source(src) == src


# string case folding and joining, which the sqlite package needed


def test_case_and_trim(run):
    assert run('"Mixed Case".lower()') == "mixed case"
    assert run('"Mixed Case".upper()') == "MIXED CASE"
    assert run('"  padded  ".trim()') == "padded"


def test_join_is_the_inverse_of_split(run):
    assert run('"a,b,c".split(",").join("-")') == "a-b-c"


def test_join_wants_strings():
    assert "join wants" in errors("let n = [1, 2].join(\",\")")[0]


def test_fields_lists_a_records_names(run):
    assert run('fields({id: 1, name: "x"})') == ["id", "name"]


def test_fields_accepts_a_type_parameter():
    # `fn f[R](row: R)` is how a function takes any record shape, so fields
    # must trust a type parameter and check at runtime.
    src = "fn names[R](row: R) -> str[] {\n  return fields(row)\n}"
    assert errors(src) == []


def test_fields_rejects_a_non_record():
    assert "fields wants a record" in errors("let n = fields(3)")[0]


# sockets


def _free_port() -> int:
    import socket as socketlib

    probe = socketlib.socket()
    probe.bind(("127.0.0.1", 0))
    port = probe.getsockname()[1]
    probe.close()
    return port


def test_connect_send_and_lines(run):
    import socket as socketlib
    import threading

    port = _free_port()
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()

    def echo_once():
        conn, _ = server.accept()
        data = conn.recv(1024)
        conn.sendall(b"echo " + data)
        conn.close()

    worker = threading.Thread(target=echo_once)
    worker.start()
    src = (
        f'let sock = connect("127.0.0.1", {port}, timeout: 5s)\n'
        'sock.send("ping\\n")\n'
        "let got = []\n"
        "for line in sock.lines() {\n"
        "  got = got + [line]\n"
        "}\n"
        "sock.close()\n"
        "got"
    )
    try:
        assert run(src) == ["echo ping"]
    finally:
        worker.join()
        server.close()


def test_connect_refused_is_a_monty_error(run):
    with pytest.raises(MontyError, match="could not connect"):
        run(f'connect("127.0.0.1", {_free_port()}, timeout: 1s)')


def test_lines_idle_timeout(run):
    import socket as socketlib
    import threading

    port = _free_port()
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()

    def accept_and_hold():
        conn, _ = server.accept()
        time.sleep(2)
        conn.close()

    worker = threading.Thread(target=accept_and_hold)
    worker.start()
    src = (
        f'let sock = connect("127.0.0.1", {port})\n'
        "for line in sock.lines(idle: 0.2s) {\n"
        "  print(line)\n"
        "}"
    )
    try:
        with pytest.raises(MontyError, match="sent nothing for"):
            run(src)
    finally:
        worker.join()
        server.close()


def test_serve_handles_one_caller_at_a_time(run):
    import socket as socketlib
    import threading

    port = _free_port()

    def caller():
        for attempt in range(50):
            try:
                client = socketlib.create_connection(("127.0.0.1", port), timeout=1)
                break
            except OSError:
                time.sleep(0.05)
        client.sendall(b"hello\n")
        reply = client.recv(1024)
        client.close()
        replies.append(reply)

    replies: list = []
    worker = threading.Thread(target=caller)
    worker.start()
    src = (
        f"let served = []\n"
        f"for sock in serve({port}).take(1) {{\n"
        "  for line in sock.lines().take(1) {\n"
        '    sock.send("got ${line}\\n")\n'
        "    served = served + [line]\n"
        "  }\n"
        "  sock.close()\n"
        "}\n"
        "served"
    )
    try:
        assert run(src) == ["hello"]
    finally:
        worker.join()
    assert replies == [b"got hello\n"]


def test_socket_types_and_effects():
    assert errors('let s = connect("h", 1)\ns.send(2)')[0].startswith("send wants")
    assert errors('connect("h")')[0] == "connect wants (host, port)"
    assert errors("serve(1).take(1)") == []
    from monty.cells import EFFECTFUL_CALLS

    assert {"connect", "serve"} <= EFFECTFUL_CALLS


# string matching


def test_matches_search_and_replace(run):
    assert run('"error: bad".matches("^error")') is True
    assert run('"fine".matches("^error")') is False
    assert run('"cost 42 dollars".search("[0-9]+")') == "42"
    assert run('"none here".search("[0-9]+") ?? "none"') == "none"
    assert run('"a-b-c".replace("-", "+")') == "a+b+c"


def test_bad_patterns_and_types_fail_early(run):
    with pytest.raises(MontyError, match="bad pattern"):
        run('"x".matches("(")')
    assert "search" in errors('"x".search(1)')[0]
    assert errors('let hit: str? = "x".search("y")') == []


def test_byte_reads_share_one_buffer(run):
    import socket as socketlib
    import threading

    port = _free_port()
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()

    def send_once():
        conn, _ = server.accept()
        conn.sendall(b"first\r\nsecond\r\n\r\nBODYBYTES-\xf0\x9f\x8e\x89-end")
        conn.close()

    worker = threading.Thread(target=send_once)
    worker.start()
    src = (
        f'let sock = connect("127.0.0.1", {port}, timeout: 5s)\n'
        "let a = sock.read_line() ?? \"?\"\n"
        "let b = sock.read_line() ?? \"?\"\n"
        "let blank = sock.read_line() ?? \"?\"\n"
        "let body = sock.read(12)\n"
        "let rest = sock.read_all()\n"
        "sock.close()\n"
        "[a, b, blank, body, rest]"
    )
    try:
        out = run(src)
    finally:
        worker.join()
        server.close()
    # read(12) stops two bytes into the emoji; the shared incremental
    # decoder keeps them so read_all resumes without corruption.
    assert out == ["first", "second", "", "BODYBYTES-", "🎉-end"]


def test_raw_bytes_round_trip(run):
    import socket as socketlib
    import threading

    port = _free_port()
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()
    seen = {}

    def echo_bytes():
        conn, _ = server.accept()
        seen["got"] = conn.recv(4)
        conn.sendall(bytes([0, 127, 128, 255]))
        conn.close()

    worker = threading.Thread(target=echo_bytes)
    worker.start()
    src = (
        f'let sock = connect("127.0.0.1", {port}, timeout: 5s)\n'
        "sock.send_raw([1, 2, 254, 255])\n"
        "let got = sock.read_raw(4)\n"
        "sock.close()\n"
        "got"
    )
    try:
        out = run(src)
    finally:
        worker.join()
        server.close()
    assert seen["got"] == bytes([1, 2, 254, 255])
    assert out == [0.0, 127.0, 128.0, 255.0]


def test_a_short_read_fails_loudly(run):
    import socket as socketlib
    import threading

    port = _free_port()
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()

    def send_little():
        conn, _ = server.accept()
        conn.sendall(b"abc")
        conn.close()

    worker = threading.Thread(target=send_little)
    worker.start()
    try:
        with pytest.raises(MontyError, match="closed after 3 of 10 bytes"):
            run(f'connect("127.0.0.1", {port}, timeout: 5s).read(10)')
    finally:
        worker.join()
        server.close()


def test_tls_against_a_plain_server_fails_loudly(run):
    import socket as socketlib
    import threading

    port = _free_port()
    server = socketlib.socket()
    server.setsockopt(socketlib.SOL_SOCKET, socketlib.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", port))
    server.listen()

    def accept_once():
        try:
            conn, _ = server.accept()
            conn.recv(1024)
            conn.close()
        except OSError:
            pass

    worker = threading.Thread(target=accept_once)
    worker.start()
    try:
        with pytest.raises(MontyError, match="could not secure the connection"):
            run(f'connect("127.0.0.1", {port}, timeout: 2s, tls: true)')
    finally:
        worker.join()
        server.close()


class ChunkedSocket:
    """A raw socket that hands over exactly the chunks it was given."""

    def __init__(self, chunks):
        self.chunks = list(chunks)
        self.timeout = None

    def recv(self, _size):
        return self.chunks.pop(0) if self.chunks else b""

    def settimeout(self, wait):
        self.timeout = wait

    def gettimeout(self):
        return self.timeout


def test_lines_survives_a_character_split_across_two_reads():
    from monty.values import Socket

    # "é" is two bytes, and a read boundary can land between them.
    socket = Socket(ChunkedSocket([b"caf\xc3", b"\xa9\nnext\n"]), "test")
    assert list(socket.m_lines()) == ["café", "next"]


def test_lines_continues_where_the_byte_readers_left_off():
    from monty.values import Socket

    socket = Socket(ChunkedSocket([b"head\nca", b"f\xc3\xa9\ntail\n"]), "test")
    assert socket.m_read_line() == "head"
    assert list(socket.m_lines()) == ["café", "tail"]


def test_lines_takes_its_idle_deadline_from_the_duration():
    from monty.values import Duration, Socket

    raw = ChunkedSocket([b"one\n"])
    socket = Socket(raw, "test")
    assert list(socket.m_lines(Duration(2.5))) == ["one"]
    assert raw.timeout == 2.5


def test_byte_read_types(run):
    assert errors('let s = connect("h", 1)\nlet line: str? = s.read_line()') == []
    assert errors('let s = connect("h", 1)\nlet body: str = s.read(4)') == []
    assert errors('let s = connect("h", 1)\nlet data: num[] = s.read_raw(4)') == []
    assert errors('let s = connect("h", 1)\ns.send_raw("no")')[0].startswith("send_raw wants")
    assert errors('connect("h", 1, tls: 3)')[0].startswith("connect's tls wants")
