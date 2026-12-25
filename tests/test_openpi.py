"""The openpi client against a server that speaks the same bytes openpi's
does, one scripted reply per observation."""

import base64
import hashlib
import socket
import struct
import threading
import time

import msgpack
import pytest
from conftest import errors

from monty.errors import MontyError
from monty.interp import Interpreter


def array(rows, dtype="<f4"):
    flat = [v for row in rows for v in row]
    return {
        b"__ndarray__": True, b"data": struct.pack(f"<{len(flat)}f", *flat),
        b"dtype": dtype, b"shape": [len(rows), len(rows[0])],
    }


def frame(opcode, data, last=True):
    size = bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack(">H", len(data))
    return bytes([opcode | (128 if last else 0)]) + size + data


GOOD = [[1, 2], [3, 4]]
SENT = "the reply wrote to the socket itself"


class Server:
    """Each reply is given the connection's send, and what it returns is
    packed as the actions."""

    def __init__(self, *replies, greeting=None):
        self.replies = list(replies)
        self.greeting = frame(2, msgpack.packb({"name": "stub"})) if greeting is None else greeting
        self.seen, self.heads, self.pongs = [], [], []
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.url = f"ws://127.0.0.1:{self.listener.getsockname()[1]}"
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        while True:
            try:
                conn, _ = self.listener.accept()
            except OSError:
                return
            threading.Thread(target=self.talk, args=(conn,), daemon=True).start()

    def talk(self, conn):
        with conn, conn.makefile("rb") as read:
            head = []
            while (line := read.readline().strip()):
                head.append(line.decode())
            self.heads.append(head)
            key = next(h.split(": ")[1] for h in head if h.startswith("Sec-WebSocket-Key"))
            magic = key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            accept = base64.b64encode(hashlib.sha1(magic.encode()).digest()).decode()
            conn.sendall(
                f"HTTP/1.1 101 OK\r\nSec-WebSocket-Accept: {accept}\r\n\r\n".encode()
                + self.greeting
            )
            while (head := read.read(2)):
                size = head[1] & 127
                if size > 125:
                    size = int.from_bytes(read.read(2 if size == 126 else 8), "big")
                mask, body = read.read(4), read.read(size)
                body = bytes(b ^ mask[i % 4] for i, b in enumerate(body))
                if head[0] & 15 == 10:
                    self.pongs.append(body)
                    continue
                self.seen.append(msgpack.unpackb(body))
                rows = self.replies.pop(0)(conn.sendall) if self.replies else GOOD
                if rows is None:
                    return
                if rows == SENT:
                    continue
                try:
                    conn.sendall(frame(2, msgpack.packb({"actions": array(rows), "note": "hi"})))
                except OSError:
                    return


@pytest.fixture
def serve():
    made = []

    def start(*replies, **options):
        made.append(Server(*replies, **options))
        return made[-1]

    yield start
    for server in made:
        server.listener.close()


def run(server, code, joints='["elbow", "grip"]', options=""):
    return Interpreter().run(
        f'use "robot"\nlet p = robot.openpi("{server.url}", {joints}{options})\n{code}'
    )


STEP = "type Step = {elbow: num[rad], grip: num}\n"
ASK = 'robot.ask(p, {state: [1, 2], prompt: "lift"})'


def test_a_reply_is_a_table_named_by_the_joints(serve):
    got = run(
        serve(),
        STEP + f"let a = {ASK}\n"
        "if a == missing { fail(\"late\") }\n"
        "[(a.steps as Table[Step]).elbow.list() as num[], [a.took as num]]",
    )
    assert got[0] == [1, 3]
    assert 0 < got[1][0] < 10


def test_an_observation_goes_out_as_numpy_arrays(serve):
    server = serve()
    run(
        server,
        "let shot = paint(3, 2, fn(x: num, y: num) => rgb(x, y, 9))\n"
        "let state: Column[num[rad]] = Column([0.5, 1.5])\n"
        'robot.ask(p, {"observation/state": state, grid: [[1, 2], [3, 4]], grip: 0.25,'
        ' images: {top: shot}, prompt: "lift"})',
    )
    seen = server.seen[0]
    assert seen["observation/state"] == {
        b"__ndarray__": True, b"data": struct.pack("<2d", 0.5, 1.5), b"dtype": "<f8", b"shape": [2],
    }
    assert seen["grid"][b"shape"] == [2, 2]
    assert (seen["grip"][b"shape"], seen["grip"][b"data"]) == ([], struct.pack("<d", 0.25))
    assert seen["prompt"] == "lift"
    top = seen["images"]["top"]
    assert (top[b"dtype"], top[b"shape"]) == ("|u1", [3, 2, 3])
    assert top[b"data"] == bytes([0, 1, 2, 0, 1, 2, 0, 0, 0, 1, 1, 1] + [9] * 6)


def test_an_image_can_go_channels_last(serve):
    server = serve()
    run(
        server,
        "let shot = paint(2, 1, fn(x: num, y: num) => rgb(x, y, 9))\nrobot.ask(p, {top: shot})",
        options=", channels_first: false",
    )
    top = server.seen[0]["top"]
    assert (top[b"shape"], top[b"data"]) == ([1, 2, 3], bytes([0, 0, 9, 1, 0, 9]))


def test_a_key_goes_on_the_handshake(serve):
    server = serve()
    run(server, "p.about", options=', key: "abc"')
    assert "Authorization: Api-Key abc" in server.heads[0]


def test_a_late_answer_is_missing_and_never_answers_the_next_question(serve):
    def slow(send):
        time.sleep(0.4)
        return [[99, 99]]

    server = serve(slow)
    got = run(
        server,
        STEP + "let late = robot.ask(p, {state: [1]}, 0.1 as num[s]) == missing\n"
        f"let a = {ASK}\n"
        "if a == missing { fail(\"late\") }\n"
        "[[if late { 1 } else { 0 }], (a.steps as Table[Step]).grip.list()]",
    )
    assert got == [[1], [2, 4]]
    assert len(server.heads) == 2


def test_a_late_answer_has_to_be_handled():
    found = errors(
        'use "robot"\nfn f(p: robot.Policy) -> Json { return robot.ask(p, {state: [1]}).steps }'
    )
    assert found == ["robot.Answer? has no field 'steps'"]


def test_pings_are_answered_and_a_split_message_is_joined(serve):
    def fussy(send):
        send(frame(9, b"there?"))
        data = msgpack.packb({"actions": array(GOOD)})
        send(frame(2, data[:7], last=False) + frame(9, b"still?") + frame(0, data[7:]))
        return GOOD

    server = serve(fussy)
    assert run(server, f"{ASK} != missing") is True
    until = time.monotonic() + 2
    while len(server.pongs) < 2 and time.monotonic() < until:
        time.sleep(0.01)
    assert server.pongs == [b"there?", b"still?"]


def test_a_ping_that_came_between_questions_is_answered(serve):
    def ping_after(send):
        send(frame(2, msgpack.packb({"actions": array(GOOD)})) + frame(9, b"idle?"))
        return SENT

    server = serve(ping_after)
    assert run(server, f"{ASK}\n{ASK} != missing") is True
    assert (server.pongs, len(server.heads)) == ([b"idle?"], 1)


def test_a_server_that_hung_up_between_questions_is_called_again(serve):
    def leave(send):
        send(frame(2, msgpack.packb({"actions": array(GOOD)})) + frame(8, b"\x03\xe8bye"))

    server = serve(leave)
    assert run(server, f"{ASK}\n{ASK} != missing") is True
    assert len(server.heads) == 2


@pytest.mark.parametrize("reply, message", [
    (lambda send: send(frame(1, b"Traceback\nValueError: no cam_high")),
     "the policy failed: ValueError: no cam_high"),
    (lambda send: [[1, 2, 3]], "gives 3 actions a step, and joints names 2"),
    (lambda send: [[1, 2], [3, float("nan")]], "the policy gave nan for grip at step 1"),
    (lambda send: send(frame(2, msgpack.packb({"state": 1}))), "no chunk of actions"),
    (lambda send: send(frame(2, b"\xc1")), "not openpi's"),
    (lambda send: send(frame(8, b"\x03\xf3full")), "closed the connection: full"),
    (lambda send: None, "it closed the connection"),
])
def test_a_reply_that_cannot_be_trusted_is_an_error(serve, reply, message):
    with pytest.raises(MontyError, match=message):
        run(serve(reply), ASK)


@pytest.mark.parametrize("seen, message", [
    ('{names: ["a", "b"]}', "not a number"),
    ("{grip: missing}", "grip is missing"),
    ("{grid: [[1, 2], [3]]}", "not all as long"),
    ("{wait: 2s}", "wait cannot go in an observation"),
    ("[1, 2]", "an observation is a record"),
])
def test_an_observation_a_policy_cannot_read_is_never_sent(serve, seen, message):
    server = serve()
    with pytest.raises(MontyError, match=message):
        run(server, f"robot.ask(p, {seen})")
    assert server.seen == []


def test_a_server_of_another_kind_is_named(serve):
    with pytest.raises(MontyError, match="not openpi's"):
        run(serve(greeting=frame(2, b"\x01")), "p.about")
